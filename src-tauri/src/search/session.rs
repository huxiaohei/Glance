//! 搜索会话（设计 9.2）：范围是素材库的搜索作为一个“虚拟根”的目录会话打开，
//! 结果按 catalog 事件推给网格，之后随查询与索引的变化发增量，并守“粘住”规则。
//!
//! 会话线程 `glance-search` 向索引线程要结果（[`Handle::session_query`]），自己登记 `FileId`、
//! 记着上一次的结果，算出差再发：`batch`（新增与分数、大小、修改时间变了的）、`removed`、
//! `renamed`（索引里记录的改名，`FileId` 不变）与 `dims`。条目的 `relPath` 是
//! `<库显示名>/<库内相对路径>`。

use crate::catalog::events::{CatalogEvent, Dim, Entry, OpenError, RenamedItem};
use crate::catalog::registry::{FileId, Registry};
use crate::library::LibraryRoot;
use crate::library::model::LibraryId;
use crate::search::events::SearchEvent;
use crate::search::query::{Clock, Scope, SearchQuery, SimilarCond, SimilarTarget};
use crate::search::worker::{Handle, QueryReq, ResolvedScope, SessionReq, SessionRow};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 索引变化后多久重算（从第一处变化算起，期间的变化并进同一次）。
pub const DEBOUNCE: Duration = Duration::from_millis(300);
/// 没有待办时多久看一眼取消标志。
const CANCEL_POLL: Duration = Duration::from_millis(250);
/// 一条 `batch` / `dims` 事件最多带这么多项。
const CHUNK: usize = 1000;

/// 范围里还没建好、判断不了的张数与离线的素材库数。
#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SearchCounts {
    pub pending: u32,
    pub offline: u32,
}

/// 库显示名：库文件夹名，重名的按顺序依次加“ (2)”“ (3)”（与已有的名字也不重）。
pub fn display_names(roots: &[PathBuf]) -> Vec<String> {
    let mut used: HashSet<String> = HashSet::new();
    roots
        .iter()
        .map(|r| {
            let base = r
                .file_name()
                .map_or_else(|| r.to_string_lossy(), |n| n.to_string_lossy())
                .replace('/', "_");
            let mut name = base.clone();
            let mut n = 1;
            while used.contains(&name) {
                n += 1;
                name = format!("{base} ({n})");
            }
            used.insert(name.clone());
            name
        })
        .collect()
}

/// 搜索会话只接素材库范围（全部或某一个库）；“当前文件夹”走原地过滤（`search_query`），
/// 不认识的库也不开。
pub fn check_scope(libs: &[LibraryRoot], query: &SearchQuery) -> Result<(), OpenError> {
    match &query.scope {
        Scope::All => Ok(()),
        Scope::Lib { id, .. } if libs.iter().any(|l| l.id == *id) => Ok(()),
        Scope::Lib { .. } | Scope::Folder => Err(OpenError::NotFound),
    }
}

pub enum Msg {
    /// 索引里这些根（索引线程的根序号）变了。
    Changed(Vec<u32>),
    /// 换查询或刷新；回信是新的计数。
    Update {
        query: Box<SearchQuery>,
        clock: Clock,
        refresh: bool,
        reply: Sender<SearchCounts>,
    },
}

/// 当前搜索会话的收件口（Tauri 托管）：索引的 `Changed` 与 `search_update` 经它送到会话线程。
#[derive(Default)]
pub struct Live {
    cur: Mutex<Option<(u32, Sender<Msg>)>>,
}

impl Live {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<(u32, Sender<Msg>)>> {
        self.cur.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 换成新的搜索会话；旧会话线程的收件口随之断开，线程退出。
    /// 并发的打开可能交错到达：只有代号比记着的更新才换，返回是否换上。
    pub fn set(&self, generation: u32, tx: Sender<Msg>) -> bool {
        let mut cur = self.lock();
        if cur.as_ref().is_some_and(|(g, _)| *g >= generation) {
            return false;
        }
        *cur = Some((generation, tx));
        true
    }

    /// 索引变了（`search` 事件 `changed` 的根序号）。没有搜索会话时什么都不做。
    pub fn changed(&self, roots: &[u32]) {
        if let Some((_, tx)) = self.lock().as_ref() {
            let _ = tx.send(Msg::Changed(roots.to_vec()));
        }
    }

    /// 同一会话换查询（`refresh` 为真或查询变了时整份重算，否则按粘住规则）；
    /// `generation` 不是当前搜索会话或会话线程已退出时为 `None`。会阻塞到重算完。
    pub fn update(
        &self,
        generation: u32,
        query: SearchQuery,
        clock: Clock,
        refresh: bool,
    ) -> Option<SearchCounts> {
        let tx = match self.lock().as_ref() {
            Some((g, tx)) if *g == generation => tx.clone(),
            _ => return None,
        };
        let (rtx, rrx) = mpsc::channel();
        tx.send(Msg::Update {
            query: Box::new(query),
            clock,
            refresh,
            reply: rtx,
        })
        .ok()?;
        rrx.recv().ok()
    }
}

/// 会话线程要用的一切。
pub struct Ctx {
    pub generation: u32,
    pub cancel: Arc<AtomicBool>,
    pub registry: Arc<Registry>,
    pub index: Handle,
    pub library: crate::library::Handle,
    /// catalog 事件（发给前端，同目录会话的 Channel）。
    pub emit: Box<dyn Fn(CatalogEvent) + Send + Sync>,
    /// `search` 事件（`sessionCounts`）。
    pub emit_search: Box<dyn Fn(SearchEvent) + Send + Sync>,
    /// 索引变化后的防抖（正式为 [`DEBOUNCE`]，测试可改短）。
    pub delay: Duration,
    /// 把查询里的 `similar` 换成参照图的特征（取不到时 `None`，结果为空）。
    pub similar: SimilarFn,
}

pub type SimilarFn = Arc<dyn Fn(&SimilarCond) -> Option<SimilarTarget> + Send + Sync>;

/// 一次求值相对上一次的差。
#[derive(Default)]
struct Diff {
    renamed: Vec<RenamedItem>,
    removed: Vec<u32>,
    upserts: Vec<Entry>,
    dims: Vec<Dim>,
    added: Vec<(u32, PathBuf)>,
}

pub struct SearchSession {
    ctx: Ctx,
    libs: Vec<LibraryRoot>,
    /// 与 `libs` 一一对应，一次会话内固定。
    names: Vec<String>,
    query: SearchQuery,
    clock: Clock,
    /// 结果：`FileId` →（记录，分数）。
    items: HashMap<u32, (SessionRow, u32)>,
    /// 索引改名记录的游标。
    cursor: u64,
    /// 上一次求值的范围涉及的索引根序号。
    slots: Vec<usize>,
    /// 上一次求值时范围里有库还没进索引线程：之后任何根变了都重算。
    partial: bool,
    counts: SearchCounts,
    /// 查重结果：一次快照，只跟上删除与改名，不随查询与索引重算。
    fixed: bool,
    /// 查重结果里各图的组号。
    dup: HashMap<u32, u32>,
}

impl SearchSession {
    /// 求第一份结果并发出 `batch` → `dims` → `metaProgress { finished }` → `done`，再交素材库线程发
    /// `rootLibs` 与全量 `annots`。`libs` 是全部素材库（清单顺序）：显示名按它定，之后换范围也不变。
    pub fn open(
        ctx: Ctx,
        libs: Vec<LibraryRoot>,
        query: SearchQuery,
        clock: Clock,
    ) -> Result<(SearchSession, SearchCounts), OpenError> {
        check_scope(&libs, &query)?;
        let names = display_names(&libs.iter().map(|l| l.root.clone()).collect::<Vec<_>>());
        let mut s = SearchSession {
            ctx,
            libs,
            names,
            query,
            clock,
            items: HashMap::new(),
            cursor: 0,
            slots: Vec::new(),
            partial: false,
            counts: SearchCounts::default(),
            fixed: false,
            dup: HashMap::new(),
        };
        let d = s.compute(true);
        s.emit_opening(d);
        let counts = s.counts;
        Ok((s, counts))
    }

    /// 查重结果作为搜索会话打开：`rows` 是（记录，组号），已按组与组内顺序排好；分数按这个顺序
    /// 从大到小给（按分数降序就是结果的顺序）。`lib` 是查重的素材库，`cursor` 是取快照时的改名游标。
    /// 快照之后已删掉或改名的文件先跟上再发；之后只跟上删除与改名，不重算、不加新图。
    pub fn open_fixed(
        ctx: Ctx,
        libs: Vec<LibraryRoot>,
        lib: LibraryId,
        rows: Vec<(SessionRow, u32)>,
        cursor: u64,
    ) -> Result<(SearchSession, SearchCounts), OpenError> {
        if !libs.iter().any(|l| l.id == lib) {
            return Err(OpenError::NotFound);
        }
        let names = display_names(&libs.iter().map(|l| l.root.clone()).collect::<Vec<_>>());
        let query = SearchQuery {
            text: String::new(),
            scope: Scope::Lib { id: lib, dir: None },
            tags: None,
            colors: None,
            formats: None,
            size: None,
            orient: None,
            rating: None,
            time: None,
            more: None,
            similar: None,
        };
        let mut s = SearchSession {
            ctx,
            libs,
            names,
            query,
            clock: Clock {
                now_ms: 0,
                tz_offset_min: 0,
            },
            items: HashMap::new(),
            cursor,
            slots: Vec::new(),
            partial: false,
            counts: SearchCounts::default(),
            fixed: true,
            dup: HashMap::new(),
        };
        let n = rows.len() as u32;
        let mut order = Vec::new();
        for (pos, (row, group)) in rows.into_iter().enumerate() {
            let id = s.ctx.registry.register(&row.path).0;
            if s.items.contains_key(&id) {
                continue;
            }
            s.dup.insert(id, group);
            s.items.insert(id, (row, n - pos as u32));
            order.push(id);
        }
        // 只为跟上快照之后的删除与改名；结果还没发出去，差不用发。
        s.compute(false);
        let mut d = Diff::default();
        for id in order {
            let Some((row, score)) = s.items.get(&id) else {
                continue;
            };
            let Some(e) = s.entry(id, row, *score) else {
                continue;
            };
            d.upserts.push(e);
            d.dims.extend(Self::dim(id, row));
            d.added.push((id, row.path.clone()));
        }
        s.emit_opening(d);
        let counts = s.counts;
        Ok((s, counts))
    }

    /// 同 [`open_fixed`](Self::open_fixed)，panic 兜成 `Unreadable`。
    pub fn open_fixed_guarded(
        ctx: Ctx,
        libs: Vec<LibraryRoot>,
        lib: LibraryId,
        rows: Vec<(SessionRow, u32)>,
        cursor: u64,
    ) -> Result<(SearchSession, SearchCounts), OpenError> {
        catch_unwind(AssertUnwindSafe(|| {
            Self::open_fixed(ctx, libs, lib, rows, cursor)
        }))
        .unwrap_or(Err(OpenError::Unreadable))
    }

    /// 第一份结果：`batch` → `dims` → `metaProgress { finished }` → `done`，再交素材库线程发
    /// `rootLibs` 与全量 `annots`。
    fn emit_opening(&self, d: Diff) {
        let generation = self.ctx.generation;
        let total = self.items.len();
        for entries in d.upserts.chunks(CHUNK) {
            self.send(CatalogEvent::Batch {
                generation,
                entries: entries.to_vec(),
            });
        }
        for items in d.dims.chunks(CHUNK) {
            self.send(CatalogEvent::Dims {
                generation,
                items: items.to_vec(),
            });
        }
        self.send(CatalogEvent::MetaProgress {
            generation,
            done: total,
            total,
            finished: true,
        });
        self.send(CatalogEvent::Done { generation, total });
        if !self.cancelled() {
            let libs = self
                .libs
                .iter()
                .zip(&self.names)
                .map(|(l, n)| (l.id, n.clone()))
                .collect();
            self.ctx
                .library
                .session_opened_virtual(generation, libs, d.added);
        }
    }

    /// 同 [`open`](Self::open)，第一次求值里的 panic 兜成 `Unreadable`（此时原会话已取消，
    /// 不能让命令展开、留下一个没有线程的会话）。
    pub fn open_guarded(
        ctx: Ctx,
        libs: Vec<LibraryRoot>,
        query: SearchQuery,
        clock: Clock,
    ) -> Result<(SearchSession, SearchCounts), OpenError> {
        catch_unwind(AssertUnwindSafe(|| Self::open(ctx, libs, query, clock)))
            .unwrap_or(Err(OpenError::Unreadable))
    }

    fn cancelled(&self) -> bool {
        self.ctx.cancel.load(Ordering::Relaxed)
    }

    fn send(&self, ev: CatalogEvent) {
        if !self.cancelled() {
            (self.ctx.emit)(ev);
        }
    }

    /// 会话线程：收 `Changed`（防抖后按粘住规则重算）与 `Update`，直到被取消或收件口断开。
    pub fn run(mut self, rx: Receiver<Msg>) {
        let mut due: Option<Instant> = None;
        loop {
            if self.cancelled() {
                return;
            }
            let wait = due.map_or(CANCEL_POLL, |d| {
                d.saturating_duration_since(Instant::now()).min(CANCEL_POLL)
            });
            let msg = match rx.recv_timeout(wait) {
                Ok(m) => Some(m),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            // 一步出错不拖垮会话：等回信的一方随回信口被丢掉而返回。
            let _ = catch_unwind(AssertUnwindSafe(|| {
                match msg {
                    Some(Msg::Changed(roots))
                        if self.partial
                            || roots.iter().any(|r| self.slots.contains(&(*r as usize))) =>
                    {
                        due.get_or_insert_with(|| Instant::now() + self.ctx.delay);
                    }
                    Some(Msg::Changed(_)) | None => {}
                    Some(Msg::Update {
                        query,
                        clock,
                        refresh,
                        reply,
                    }) => {
                        // 不接“当前文件夹”与不认识的库：会话不变。查重结果不换查询。
                        if !self.fixed && check_scope(&self.libs, &query).is_ok() {
                            let full = refresh || *query != self.query;
                            self.query = *query;
                            self.clock = clock;
                            self.apply(full);
                            due = None;
                        }
                        let _ = reply.send(self.counts);
                    }
                }
                if due.is_some_and(|d| Instant::now() >= d) {
                    due = None;
                    let before = self.counts;
                    self.apply(false);
                    if self.counts != before && !self.cancelled() {
                        (self.ctx.emit_search)(SearchEvent::SessionCounts {
                            generation: self.ctx.generation,
                            pending: self.counts.pending,
                            offline: self.counts.offline,
                        });
                    }
                }
            }));
        }
    }

    /// 重算并发出增量：`renamed` → `removed` → `batch` → `dims`，再补发新图的 `annots`。
    fn apply(&mut self, full: bool) {
        let d = self.compute(full);
        let generation = self.ctx.generation;
        if !d.renamed.is_empty() {
            self.send(CatalogEvent::Renamed {
                generation,
                items: d.renamed,
            });
        }
        if !d.removed.is_empty() {
            self.send(CatalogEvent::Removed {
                generation,
                ids: d.removed,
            });
        }
        for entries in d.upserts.chunks(CHUNK) {
            self.send(CatalogEvent::Batch {
                generation,
                entries: entries.to_vec(),
            });
        }
        for items in d.dims.chunks(CHUNK) {
            self.send(CatalogEvent::Dims {
                generation,
                items: items.to_vec(),
            });
        }
        if !self.cancelled() {
            self.ctx.library.annots_for(generation, d.added);
        }
    }

    /// 查询的范围：只在会话的素材库里（之后新登记的库不进来）。
    fn resolve(&self) -> ResolvedScope {
        match &self.query.scope {
            Scope::All => self
                .ctx
                .index
                .libs_scope(Some(self.libs.iter().map(|l| l.uid.clone()).collect())),
            Scope::Lib { id, dir } => {
                let Some(l) = self.libs.iter().find(|l| l.id == *id) else {
                    return ResolvedScope::default();
                };
                let mut scope = self.ctx.index.libs_scope(Some(vec![l.uid.clone()]));
                if let Some(d) = dir.as_deref().filter(|d| !d.is_empty()) {
                    for r in &mut scope.roots {
                        r.1 = Some(d.to_string());
                    }
                }
                scope
            }
            Scope::Folder => ResolvedScope::default(),
        }
    }

    fn rel_path(&self, row: &SessionRow) -> Option<String> {
        let i = self.libs.iter().position(|l| l.uid == row.uid)?;
        Some(format!("{}/{}", self.names[i], row.rel))
    }

    fn entry(&self, id: u32, row: &SessionRow, score: u32) -> Option<Entry> {
        Some(Entry {
            id,
            rel_path: self.rel_path(row)?,
            size: row.size,
            mtime_ms: row.mtime_ms,
            score: Some(score),
            dup: self.dup.get(&id).copied(),
        })
    }

    fn dim(id: u32, row: &SessionRow) -> Option<Dim> {
        let known = row.w > 0 && row.h > 0;
        (known || row.shot_ms.is_some()).then(|| Dim {
            id,
            w: known.then_some(row.w),
            h: known.then_some(row.h),
            shot: row.shot_ms,
        })
    }

    /// 求值并更新结果。`full` 为假时守粘住规则：已在结果里、文件仍在、仍在范围里的保留；
    /// 为真时按当前条件整份重算。
    fn compute(&mut self, full: bool) -> Diff {
        let scope = self.resolve();
        self.slots = scope.roots.iter().map(|r| r.0).collect();
        let expected = match self.query.scope {
            Scope::All => self.libs.len(),
            Scope::Lib { .. } | Scope::Folder => 1,
        };
        self.partial = self.slots.len() < expected;
        let ids: Vec<u32> = self.items.keys().copied().collect();
        let keep = ids
            .iter()
            .map(|id| {
                let row = &self.items[id].0;
                (row.uid.clone(), row.rel.clone())
            })
            .collect();
        // 参照图取不到（外部图已被挤出、文件读不出）时不给结果，免得拿“没有相似条件”的全集充数。
        let similar = self.query.similar.is_some();
        let target = self
            .query
            .similar
            .as_ref()
            .and_then(|c| (self.ctx.similar)(c));
        let missing = similar && target.is_none();
        let resp = self.ctx.index.session_query(SessionReq {
            query: QueryReq {
                query: self.query.clone(),
                clock: self.clock,
                scope,
                similar: target,
            },
            keep,
            since: self.cursor,
            fixed: self.fixed,
        });
        self.cursor = resp.cursor;
        self.counts = if missing {
            SearchCounts::default()
        } else {
            SearchCounts {
                pending: resp.pending,
                offline: resp.offline,
            }
        };
        let hits = if missing { Vec::new() } else { resp.hits };
        let mut scores: HashMap<(String, String), u32> = hits
            .iter()
            .map(|(r, sc)| ((r.uid.clone(), r.rel.clone()), *sc))
            .collect();

        let mut d = Diff::default();
        for (id, now) in ids.into_iter().zip(resp.kept) {
            let Some((old, old_score)) = self.items.remove(&id) else {
                continue;
            };
            let Some(row) = now else {
                d.removed.push(id);
                continue;
            };
            let hit = scores.remove(&(row.uid.clone(), row.rel.clone()));
            if full && hit.is_none() {
                d.removed.push(id);
                continue;
            }
            if row.path != old.path {
                // 索引里的改名：登记表跟着换，`FileId` 不变。换不过去（期间被别处登记成了别的号）
                // 就按移出处理，新路径作为新图再加入。
                let moved = self.ctx.registry.rename(&old.path, &row.path) == Some(FileId(id))
                    || self.ctx.registry.path(FileId(id)).as_ref() == Some(&row.path);
                if !moved {
                    d.removed.push(id);
                    if let Some(sc) = hit {
                        scores.insert((row.uid.clone(), row.rel.clone()), sc);
                    }
                    continue;
                }
                if let Some(rel_path) = self.rel_path(&row) {
                    d.renamed.push(RenamedItem { id, rel_path });
                }
            }
            let score = hit.unwrap_or(old_score);
            if (row.size, row.mtime_ms, score) != (old.size, old.mtime_ms, old_score)
                && let Some(e) = self.entry(id, &row, score)
            {
                d.upserts.push(e);
            }
            if (row.w, row.h, row.shot_ms) != (old.w, old.h, old.shot_ms)
                && let Some(dim) = Self::dim(id, &row)
            {
                d.dims.push(dim);
            }
            self.items.insert(id, (row, score));
        }
        for (row, _) in hits {
            let Some(score) = scores.remove(&(row.uid.clone(), row.rel.clone())) else {
                continue;
            };
            let id = self.ctx.registry.register(&row.path).0;
            if self.items.contains_key(&id) {
                continue;
            }
            let Some(e) = self.entry(id, &row, score) else {
                continue;
            };
            d.upserts.push(e);
            d.dims.extend(Self::dim(id, &row));
            d.added.push((id, row.path.clone()));
            self.items.insert(id, (row, score));
        }
        d
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::events::{CatalogEvent, Entry, OpenError};
    use crate::catalog::reconcile::FsHint;
    use crate::catalog::registry::{FileId, Registry};
    use crate::decode::Decoder;
    use crate::library::LibraryRoot;
    use crate::library::model::LibraryId;
    use crate::search::build::{run_features, run_meta};
    use crate::search::events::SearchEvent;
    use crate::search::mirror::{AnnotLite, Mirror};
    use crate::search::query::{Clock, SearchQuery};
    use crate::search::worker::{Handle, LibRoot, Runner};
    use crate::thumbs::ThumbCache;
    use glance_imaging::testkit::color_blocks;
    use serde_json::json;
    use std::path::PathBuf;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    const CLOCK: Clock = Clock {
        now_ms: 0,
        tz_offset_min: 0,
    };

    struct World {
        _dir: tempfile::TempDir,
        base: PathBuf,
        registry: Arc<Registry>,
        index: Handle,
        live: Arc<Live>,
        events: Arc<Mutex<Vec<CatalogEvent>>>,
        libs: Vec<LibraryRoot>,
    }

    impl World {
        /// 两个同名素材库 `a/参考图`（cat、dog）与 `b/参考图`（cat2），索引建完才返回。
        fn new() -> World {
            let dir = tempfile::tempdir().unwrap();
            let base = std::fs::canonicalize(dir.path()).unwrap();
            let registry = Arc::new(Registry::default());
            let thumbs = ThumbCache::new(base.join("cache").join("thumbs"));
            let runner = Runner {
                meta: Box::new(run_meta),
                features: Box::new(move |p| run_features(p, &thumbs, Decoder::SYSTEM)),
                gate: Decoder::SYSTEM.gate,
            };
            let live = Arc::new(Live::default());
            let to_live = live.clone();
            let index = Handle::start_with(
                base.join("cache"),
                registry.clone(),
                runner,
                2,
                Duration::from_secs(5),
                Box::new(move |e| {
                    if let SearchEvent::Changed { roots } = &e {
                        to_live.changed(roots);
                    }
                }),
            );
            let w = World {
                _dir: dir,
                base: base.clone(),
                registry,
                index,
                live,
                events: Arc::default(),
                libs: vec![
                    LibraryRoot {
                        id: LibraryId(1),
                        uid: "A".into(),
                        root: base.join("a/参考图"),
                    },
                    LibraryRoot {
                        id: LibraryId(2),
                        uid: "B".into(),
                        root: base.join("b/参考图"),
                    },
                ],
            };
            for f in ["a/参考图/cat.png", "a/参考图/dog.png", "b/参考图/cat2.png"] {
                w.put(f);
            }
            w.index.libraries(
                w.libs
                    .iter()
                    .map(|l| LibRoot {
                        id: l.id.0,
                        uid: l.uid.clone(),
                        root: l.root.clone(),
                        online: true,
                    })
                    .collect(),
            );
            let end = Instant::now() + Duration::from_secs(30);
            loop {
                let st = w.index.status();
                if st.total == 3 && st.indexed == 3 {
                    break;
                }
                assert!(Instant::now() < end, "索引没建完：{st:?}");
                std::thread::sleep(Duration::from_millis(10));
            }
            w
        }

        fn put(&self, rel: &str) {
            let p = self.base.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, color_blocks(16, 8, &[([200, 10, 10, 255], 1.0)])).unwrap();
        }

        fn id(&self, rel: &str) -> u32 {
            self.registry.register(&self.base.join(rel)).0
        }

        fn ctx(&self, generation: u32) -> Ctx {
            let sink = self.events.clone();
            Ctx {
                generation,
                cancel: Arc::new(AtomicBool::new(false)),
                registry: self.registry.clone(),
                index: self.index.clone(),
                library: crate::library::Handle::recording().0,
                emit: Box::new(move |e| sink.lock().unwrap().push(e)),
                emit_search: Box::new(|_| {}),
                delay: Duration::from_millis(20),
                similar: Arc::new(|_| None),
            }
        }

        /// 开会话并起会话线程（经 `live` 收消息）。
        fn open(&self, generation: u32, q: serde_json::Value) -> SearchCounts {
            let (s, counts) =
                SearchSession::open(self.ctx(generation), self.libs.clone(), query(q), CLOCK)
                    .unwrap();
            let (tx, rx) = std::sync::mpsc::channel();
            self.live.set(generation, tx);
            std::thread::spawn(move || s.run(rx));
            counts
        }

        fn take(&self) -> Vec<CatalogEvent> {
            std::mem::take(&mut *self.events.lock().unwrap())
        }

        /// 等到收到的事件满足 `done`，返回这期间的全部事件。
        fn wait(&self, what: &str, done: impl Fn(&[CatalogEvent]) -> bool) -> Vec<CatalogEvent> {
            let end = Instant::now() + Duration::from_secs(10);
            loop {
                let ev = self.events.lock().unwrap().clone();
                if done(&ev) {
                    self.events.lock().unwrap().clear();
                    return ev;
                }
                assert!(Instant::now() < end, "等不到{what}：{ev:?}");
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }

    fn query(q: serde_json::Value) -> SearchQuery {
        let mut v = json!({"text": "", "scope": {"kind": "all"}});
        v.as_object_mut()
            .unwrap()
            .extend(q.as_object().unwrap().clone());
        serde_json::from_value(v).unwrap()
    }

    fn removed_ids(ev: &[CatalogEvent]) -> Vec<u32> {
        ev.iter()
            .flat_map(|e| match e {
                CatalogEvent::Removed { ids, .. } => ids.clone(),
                _ => Vec::new(),
            })
            .collect()
    }

    fn batch_entries(ev: &[CatalogEvent]) -> Vec<Entry> {
        ev.iter()
            .flat_map(|e| match e {
                CatalogEvent::Batch { entries, .. } => entries.clone(),
                _ => Vec::new(),
            })
            .collect()
    }

    #[test]
    fn a_session_with_similar_asks_the_resolver_and_empties_when_it_says_none() {
        let w = World::new();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        let mut ctx = w.ctx(6);
        ctx.similar = Arc::new(move |c| {
            log.lock().unwrap().push(c.clone());
            None
        });
        let q = query(json!({"similar": {"probe": 3, "label": "x"}}));
        let (_s, counts) = SearchSession::open(ctx, w.libs.clone(), q, CLOCK).unwrap();
        assert_eq!(counts, SearchCounts::default());
        assert_eq!(asked.lock().unwrap().len(), 1);
        // 没有相似条件时同样的会话里有三张图：说明上面的空结果来自“参照图取不到”。
        let ev = w.take();
        assert!(batch_entries(&ev).is_empty(), "{ev:?}");
        let counts = w.open(7, json!({}));
        assert_eq!(counts, SearchCounts::default());
        assert_eq!(batch_entries(&w.take()).len(), 3);
    }

    #[test]
    fn display_names_number_duplicates_in_list_order() {
        let names = display_names(&[
            PathBuf::from("/a/参考图"),
            PathBuf::from("/b/角色"),
            PathBuf::from("/c/参考图"),
            PathBuf::from("/d/参考图"),
        ]);
        assert_eq!(names, ["参考图", "角色", "参考图 (2)", "参考图 (3)"]);
    }

    #[test]
    fn opening_emits_batch_dims_meta_progress_then_done() {
        let w = World::new();
        let counts = w.open(5, json!({}));
        assert_eq!(
            counts,
            SearchCounts {
                pending: 0,
                offline: 0
            }
        );
        let ev = w.take();
        let kinds: Vec<&str> = ev
            .iter()
            .map(|e| match e {
                CatalogEvent::Batch { .. } => "batch",
                CatalogEvent::Dims { .. } => "dims",
                CatalogEvent::MetaProgress { finished: true, .. } => "meta",
                CatalogEvent::Done { .. } => "done",
                _ => "other",
            })
            .collect();
        assert_eq!(kinds, ["batch", "dims", "meta", "done"], "{ev:?}");
        assert!(ev.iter().all(|e| match e {
            CatalogEvent::Batch { generation, .. }
            | CatalogEvent::Dims { generation, .. }
            | CatalogEvent::MetaProgress { generation, .. }
            | CatalogEvent::Done { generation, .. } => *generation == 5,
            _ => false,
        }));
        let mut rels: Vec<(u32, String)> = batch_entries(&ev)
            .into_iter()
            .map(|e| {
                assert!(e.score.is_some());
                (e.id, e.rel_path)
            })
            .collect();
        rels.sort();
        let mut want = vec![
            (w.id("a/参考图/cat.png"), "参考图/cat.png".to_string()),
            (w.id("a/参考图/dog.png"), "参考图/dog.png".to_string()),
            (w.id("b/参考图/cat2.png"), "参考图 (2)/cat2.png".to_string()),
        ];
        want.sort();
        assert_eq!(rels, want);
        assert!(ev.iter().any(|e| matches!(
            e,
            CatalogEvent::Dims { items, .. } if items.len() == 3 && items.iter().all(|d| d.w == Some(16) && d.h == Some(8))
        )));
        assert!(ev.contains(&CatalogEvent::Done {
            generation: 5,
            total: 3
        }));
    }

    #[test]
    fn folder_scope_cannot_open_a_search_session() {
        let w = World::new();
        let r = SearchSession::open(
            w.ctx(1),
            w.libs.clone(),
            query(json!({"scope": {"kind": "folder"}})),
            CLOCK,
        );
        assert!(matches!(r, Err(OpenError::NotFound)));
        assert!(w.take().is_empty());
    }

    #[test]
    fn single_library_scope_lists_only_that_library() {
        let w = World::new();
        w.open(2, json!({"scope": {"kind": "lib", "id": 2}}));
        let rels: Vec<String> = batch_entries(&w.take())
            .into_iter()
            .map(|e| e.rel_path)
            .collect();
        assert_eq!(rels, ["参考图 (2)/cat2.png"]);
    }

    #[test]
    fn update_with_new_text_sends_only_the_difference() {
        let w = World::new();
        w.open(3, json!({}));
        w.take();
        let counts = w
            .live
            .update(3, query(json!({"text": "cat"})), CLOCK, false)
            .unwrap();
        assert_eq!(counts, SearchCounts::default());
        let ev = w.take();
        assert_eq!(removed_ids(&ev), [w.id("a/参考图/dog.png")], "{ev:?}");
        let fresh: Vec<u32> = batch_entries(&ev).iter().map(|e| e.id).collect();
        for id in &fresh {
            assert!(
                [w.id("a/参考图/cat.png"), w.id("b/参考图/cat2.png")].contains(id),
                "只为分数变了的已有条目发 batch：{ev:?}"
            );
        }
        // 再放宽：dog 回来，已在的不重发。
        w.live.update(3, query(json!({})), CLOCK, false).unwrap();
        let ev = w.take();
        assert!(removed_ids(&ev).is_empty());
        assert!(
            batch_entries(&ev)
                .iter()
                .any(|e| e.id == w.id("a/参考图/dog.png") && e.rel_path == "参考图/dog.png")
        );
        // 别的会话代号：不理。
        assert!(w.live.update(99, query(json!({})), CLOCK, false).is_none());
    }

    #[test]
    fn results_stick_until_the_file_goes_or_the_user_refreshes() {
        let w = World::new();
        w.open(4, json!({"tags": {"none": true}}));
        assert_eq!(batch_entries(&w.take()).len(), 3);
        let cat = w.id("a/参考图/cat.png");
        let dog = w.id("a/参考图/dog.png");
        // 给 cat 打标签：不再满足“没有标签”，但粘在结果里。
        w.index.mirror(Mirror::Delta {
            uid: "A".into(),
            upserts: vec![(
                "cat.png".into(),
                AnnotLite {
                    tags: vec!["猫".into()],
                    ..Default::default()
                },
            )],
            removes: Vec::new(),
        });
        // dog 被删：立即移出。
        std::fs::remove_file(w.base.join("a/参考图/dog.png")).unwrap();
        w.index
            .hints(vec![FsHint::Touched(w.base.join("a/参考图/dog.png"))]);
        let ev = w.wait("dog 移出", |ev| removed_ids(ev).contains(&dog));
        assert!(!removed_ids(&ev).contains(&cat), "{ev:?}");
        // 同一查询刷新：整份重算，cat 这时离开。
        w.live
            .update(4, query(json!({"tags": {"none": true}})), CLOCK, true)
            .unwrap();
        assert_eq!(removed_ids(&w.take()), [cat]);
    }

    #[test]
    fn a_library_reaching_the_index_later_joins_the_results() {
        let mut w = World::new();
        w.put("c/角色/hero.png");
        w.libs.push(LibraryRoot {
            id: LibraryId(3),
            uid: "C".into(),
            root: w.base.join("c/角色"),
        });
        w.open(7, json!({}));
        assert_eq!(batch_entries(&w.take()).len(), 3);
        w.index.libraries(
            w.libs
                .iter()
                .map(|l| LibRoot {
                    id: l.id.0,
                    uid: l.uid.clone(),
                    root: l.root.clone(),
                    online: true,
                })
                .collect(),
        );
        let hero = w.id("c/角色/hero.png");
        let ev = w.wait("新库的图", |ev| {
            batch_entries(ev).iter().any(|e| e.id == hero)
        });
        assert!(
            batch_entries(&ev)
                .iter()
                .any(|e| e.id == hero && e.rel_path == "角色/hero.png")
        );
    }

    #[test]
    fn an_older_session_never_replaces_a_newer_one_in_live() {
        let live = Live::default();
        let (tx1, rx1) = std::sync::mpsc::channel();
        let (tx2, rx2) = std::sync::mpsc::channel();
        // 两次 search_open 交错：B（代号 2）先登记，A（代号 1）后到。
        assert!(live.set(2, tx2));
        assert!(!live.set(1, tx1), "旧代号不得顶掉新会话");
        live.changed(&[0]);
        assert!(matches!(rx2.try_recv(), Ok(Msg::Changed(_))));
        assert!(rx1.try_recv().is_err());
        assert!(live.update(1, query(json!({})), CLOCK, false).is_none());
        // 更新的代号照常换上。
        let (tx3, rx3) = std::sync::mpsc::channel();
        assert!(live.set(3, tx3));
        live.changed(&[0]);
        assert!(matches!(rx3.try_recv(), Ok(Msg::Changed(_))));
    }

    #[test]
    fn a_panic_in_the_first_evaluation_is_an_open_error() {
        let w = World::new();
        let mut ctx = w.ctx(8);
        ctx.emit = Box::new(|_| panic!("测试里故意的 panic"));
        let r = SearchSession::open_guarded(ctx, w.libs.clone(), query(json!({})), CLOCK);
        assert!(matches!(r, Err(OpenError::Unreadable)));
        // 不认识的范围照常是 NotFound。
        let r = SearchSession::open_guarded(
            w.ctx(9),
            w.libs.clone(),
            query(json!({"scope": {"kind": "folder"}})),
            CLOCK,
        );
        assert!(matches!(r, Err(OpenError::NotFound)));
    }

    #[test]
    fn rename_keeps_the_file_id() {
        let w = World::new();
        w.open(6, json!({}));
        w.take();
        let cat = w.id("a/参考图/cat.png");
        let from = w.base.join("a/参考图/cat.png");
        let to = w.base.join("a/参考图/kitten.png");
        std::fs::rename(&from, &to).unwrap();
        w.index.hints(vec![FsHint::Renamed {
            from: from.clone(),
            to: to.clone(),
        }]);
        let ev = w.wait("renamed", |ev| {
            ev.iter().any(|e| matches!(e, CatalogEvent::Renamed { .. }))
        });
        assert!(ev.contains(&CatalogEvent::Renamed {
            generation: 6,
            items: vec![crate::catalog::events::RenamedItem {
                id: cat,
                rel_path: "参考图/kitten.png".into(),
            }],
        }));
        assert!(!removed_ids(&ev).contains(&cat), "{ev:?}");
        assert!(batch_entries(&ev).iter().all(|e| e.id == cat), "{ev:?}");
        assert_eq!(w.registry.path(FileId(cat)), Some(to.clone()));
        assert_eq!(w.registry.register(&to).0, cat);
    }
}
