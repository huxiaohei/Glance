//! 搜索的前端命令（设计 9.1 原地过滤、9.2 搜索会话）。

use super::dup::{self, DupMode, DupState};
use super::events::SmartCount;
use super::query::{Clock, SearchQuery};
use super::session;
use super::smart::{SmartFolder, SmartStore};
use super::worker::{Handle, KnownFn, QueryReq};
use crate::catalog::events::{CatalogEvent, OpenError, RootInfo, RootKind};
use crate::catalog::registry::Registry;
use crate::catalog::session::Sessions;
use crate::library::model::LibraryId;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::ipc::Channel;
use tauri::{Emitter, Manager};

/// 前端的时钟：`tzOffsetMin` 是当地比 UTC 快的分钟数。
#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ClockArg {
    pub now_ms: i64,
    pub tz_offset_min: i32,
}

impl From<ClockArg> for Clock {
    fn from(c: ClockArg) -> Clock {
        Clock {
            now_ms: c.now_ms,
            tz_offset_min: c.tz_offset_min,
        }
    }
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScoredId {
    pub id: u32,
    pub score: u32,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SearchQueryResult {
    /// 已按相关度排好。
    pub items: Vec<ScoredId>,
    pub pending: u32,
    pub offline: u32,
}

/// 在当前目录会话的根涉及的索引里求值，只返回当前会话里的 `FileId`；
/// `generation` 不是当前会话时返回空结果。
#[tauri::command]
pub async fn search_query(
    query: SearchQuery,
    clock: ClockArg,
    generation: u32,
    app: tauri::AppHandle,
) -> SearchQueryResult {
    tauri::async_runtime::spawn_blocking(move || {
        run_query(
            &app.state::<Sessions>(),
            &app.state::<Handle>(),
            query,
            clock.into(),
            generation,
        )
    })
    .await
    .unwrap_or_default()
}

/// [`search_query`] 的主体（不依赖 Tauri）。
pub(crate) fn run_query(
    sessions: &Sessions,
    index: &Handle,
    query: SearchQuery,
    clock: Clock,
    generation: u32,
) -> SearchQueryResult {
    // 相似的参照图要由之后的命令取特征：这里还接不上，宁可不给结果也不给不相干的结果。
    if query.similar.is_some() {
        return SearchQueryResult::default();
    }
    let Some((root, recursive, version)) = sessions.known_head(generation) else {
        return SearchQueryResult::default();
    };
    // 快照只在索引线程要核对时才复制（版本变了、根不在素材库里）。
    let sink = sessions.known_sink();
    let known: KnownFn = Box::new(move || {
        sink.lock()
            .unwrap_or_else(|e| e.into_inner())
            .items_of(generation)
    });
    let scope = index.folder_scope(generation, root, recursive, version, known);
    let resp = index.query(QueryReq {
        query,
        clock,
        scope,
        similar: None,
    });
    // 只留当前会话里的文件；求值期间换了会话，这份结果已没人要。
    let Some(hits) = sessions.known_retain(generation, resp.hits) else {
        return SearchQueryResult::default();
    };
    SearchQueryResult {
        items: hits
            .into_iter()
            .map(|(id, score)| ScoredId { id: id.0, score })
            .collect(),
        pending: resp.pending,
        offline: resp.offline,
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SearchOpened {
    pub root: RootInfo,
    pub pending: u32,
    pub offline: u32,
}

/// 范围是素材库（全部或某一个）的搜索作为搜索会话打开（设计 9.2）：取消原目录会话，
/// 结果经 `on_event` 按 catalog 事件推送（同 `open_path`，事件可能先于本命令的响应到达）。
/// `name` 只用于显示（“搜索结果”或智能文件夹名）。范围是“当前文件夹”或不认识的库时 `NotFound`，
/// 原会话不受影响。
#[tauri::command]
pub async fn search_open(
    query: SearchQuery,
    clock: ClockArg,
    name: String,
    seq: u64,
    on_event: Channel<CatalogEvent>,
    app: tauri::AppHandle,
) -> Result<SearchOpened, OpenError> {
    // 先登记序号：之后到达的、序号更小的请求即使更晚走到 begin 也会被拒绝。
    app.state::<Sessions>().note(seq);
    tauri::async_runtime::spawn_blocking(move || {
        open_session(&app, query, clock.into(), name, seq, on_event)
    })
    .await
    .map_err(|_| OpenError::Unreadable)?
}

fn open_session(
    app: &tauri::AppHandle,
    query: SearchQuery,
    clock: Clock,
    name: String,
    seq: u64,
    on_event: Channel<CatalogEvent>,
) -> Result<SearchOpened, OpenError> {
    let libs = app.state::<crate::library::Handle>().session_libs();
    session::check_scope(&libs, &query)?;
    start_virtual(app, libs, name, seq, on_event, |ctx, libs| {
        session::SearchSession::open_guarded(ctx, libs, query, clock)
    })
}

/// 取消原目录会话、开一个虚拟根的搜索会话（`open` 求第一份结果并发出事件）并起会话线程。
fn start_virtual(
    app: &tauri::AppHandle,
    libs: Vec<crate::library::LibraryRoot>,
    name: String,
    seq: u64,
    on_event: Channel<CatalogEvent>,
    open: impl FnOnce(
        session::Ctx,
        Vec<crate::library::LibraryRoot>,
    ) -> Result<(session::SearchSession, session::SearchCounts), OpenError>,
) -> Result<SearchOpened, OpenError> {
    let sessions = app.state::<Sessions>();
    let library = app.state::<crate::library::Handle>().inner().clone();
    let (generation, cancel) = sessions.begin(seq).ok_or(OpenError::Superseded)?;
    // 上一个目录会话已被取代：素材库线程不再把它的根当作正在看的目录。
    library.session_closed(generation);
    // 文件操作的提示由 `Sessions::hint` 交给索引线程，会话线程只看索引的变化：收件口没人收。
    let (hints, _) = std::sync::mpsc::channel();
    sessions.attach_virtual(
        generation,
        libs.iter().map(|l| l.root.clone()).collect(),
        hints,
    );
    let (tx, rx) = std::sync::mpsc::channel();
    // 并发的打开交错时，较旧的这一次不得顶掉较新的会话收件口。
    if !app.state::<Arc<session::Live>>().set(generation, tx) || cancel.load(Ordering::Relaxed) {
        return Err(OpenError::Superseded);
    }
    let emitter = app.clone();
    let ctx = session::Ctx {
        generation,
        cancel,
        registry: app.state::<Arc<Registry>>().inner().clone(),
        index: app.state::<Handle>().inner().clone(),
        library,
        // webview 可能已经消失，发送失败不是错误。
        emit: Box::new(move |e| {
            let _ = on_event.send(e);
        }),
        emit_search: Box::new(move |e| {
            let _ = emitter.emit(super::events::EVENT, e);
        }),
        delay: session::DEBOUNCE,
    };
    let (s, counts) = open(ctx, libs)?;
    std::thread::Builder::new()
        .name("glance-search".into())
        .spawn(move || s.run(rx))
        .map_err(|_| OpenError::Unreadable)?;
    Ok(SearchOpened {
        root: RootInfo {
            generation,
            kind: RootKind::Search,
            path: String::new(),
            name,
            recursive: true,
            focus: None,
        },
        pending: counts.pending,
        offline: counts.offline,
    })
}

/// 查找一个素材库里的重复图片（设计 10.6）：在后台线程上算（进度经 `search` 事件 `dupProgress`，
/// [`search_dup_cancel`] 或新的查重可取消），算完把结果作为搜索会话打开（同 [`search_open`]：
/// 取消原目录会话，事件经 `on_event` 推送）。条目带组号 `dup`，分数按结果顺序从大到小；
/// 会话是一次快照，不随索引重算，文件被删照常 `removed`。不认识的库、库不在索引里或离线 →
/// `NotFound`；被取消或被更新的打开请求取代 → `Superseded`（不开会话）。
#[tauri::command]
pub async fn search_dup(
    lib: LibraryId,
    mode: DupMode,
    name: String,
    seq: u64,
    on_event: Channel<CatalogEvent>,
    app: tauri::AppHandle,
) -> Result<RootInfo, OpenError> {
    app.state::<Sessions>().note(seq);
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<DupState>();
        let cancel = state.begin();
        let r = run_dup(&app, lib, mode, name, seq, on_event, &cancel);
        state.end(&cancel);
        r
    })
    .await
    .map_err(|_| OpenError::Unreadable)?
}

fn run_dup(
    app: &tauri::AppHandle,
    lib: LibraryId,
    mode: DupMode,
    name: String,
    seq: u64,
    on_event: Channel<CatalogEvent>,
    cancel: &AtomicBool,
) -> Result<RootInfo, OpenError> {
    let libs = app.state::<crate::library::Handle>().session_libs();
    let uid = libs
        .iter()
        .find(|l| l.id == lib)
        .map(|l| l.uid.clone())
        .ok_or(OpenError::NotFound)?;
    let index = app.state::<Handle>().inner().clone();
    let emitter = app.clone();
    let progress = move |done: u32, total: u32| {
        let _ = emitter.emit(
            super::events::EVENT,
            super::events::SearchEvent::DupProgress { done, total },
        );
    };
    let job = dup::Job {
        index: &index,
        uid: &uid,
        mode,
        cancel,
        progress: &progress,
    };
    let opened = dup::run(job, |found| {
        start_virtual(app, libs, name, seq, on_event, |ctx, libs| {
            session::SearchSession::open_fixed_guarded(ctx, libs, lib, found.rows, found.cursor)
        })
    })?;
    Ok(opened.root)
}

/// 取消正在算的查重（没有时什么都不做）；被取消的那一次不开会话。
#[tauri::command]
pub async fn search_dup_cancel(app: tauri::AppHandle) {
    app.state::<DupState>().cancel();
}

/// 同一搜索会话换查询（查询变了或 `refresh` 时整份重算，否则按粘住规则）。
/// 范围是“当前文件夹”或不认识的库时会话不变，返回当前计数；`generation` 不是当前搜索会话时返回空计数。
#[tauri::command]
pub async fn search_update(
    generation: u32,
    query: SearchQuery,
    clock: ClockArg,
    refresh: bool,
    app: tauri::AppHandle,
) -> session::SearchCounts {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<Arc<session::Live>>()
            .update(generation, query, clock.into(), refresh)
            .unwrap_or_default()
    })
    .await
    .unwrap_or_default()
}

/// 前端的时区偏移：智能文件夹计数里“今天 / 最近 N 天”按最近一次给的值算（缺省 0）。
#[tauri::command]
pub async fn search_clock(clock: ClockArg, app: tauri::AppHandle) {
    app.state::<Handle>().smart_tz(clock.tz_offset_min);
}

/// 在工作线程上跑智能文件夹清单的读写（会写配置文件）。
async fn smart_blocking<T: Send + 'static>(
    app: tauri::AppHandle,
    f: impl FnOnce(&SmartStore) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(move || f(&app.state::<Arc<SmartStore>>()))
        .await
        .map_err(|_| "failed".to_string())?
}

/// 智能文件夹最近一次算出的计数；第一次算出之前为空（之后到的 `smartCounts` 事件会补上）。
#[tauri::command]
pub async fn smart_counts(app: tauri::AppHandle) -> Vec<SmartCount> {
    app.state::<Handle>().smart_counts()
}

#[tauri::command]
pub async fn smart_list(app: tauri::AppHandle) -> Result<Vec<SmartFolder>, String> {
    smart_blocking(app, |s| Ok(s.list())).await
}

/// 名字 trim 后 1 到 64 字，否则 `Err("badName")`。
#[tauri::command]
pub async fn smart_save(
    name: String,
    query: SearchQuery,
    app: tauri::AppHandle,
) -> Result<SmartFolder, String> {
    smart_blocking(app, move |s| s.add(&name, query)).await
}

#[tauri::command]
pub async fn smart_update(
    id: u32,
    query: SearchQuery,
    app: tauri::AppHandle,
) -> Result<(), String> {
    smart_blocking(app, move |s| s.update(id, query)).await
}

#[tauri::command]
pub async fn smart_rename(id: u32, name: String, app: tauri::AppHandle) -> Result<(), String> {
    smart_blocking(app, move |s| s.rename(id, &name)).await
}

#[tauri::command]
pub async fn smart_delete(id: u32, app: tauri::AppHandle) -> Result<(), String> {
    smart_blocking(app, move |s| s.delete(id)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::registry::Registry;
    use crate::catalog::session::{self, resolve_open_target};
    use crate::decode::Decoder;
    use crate::search::build::{run_features, run_meta};
    use crate::search::worker::{LibRoot, Runner};
    use crate::thumbs::ThumbCache;
    use glance_imaging::testkit::color_blocks;
    use serde_json::json;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;

    struct World {
        _dir: tempfile::TempDir,
        base: PathBuf,
        registry: Arc<Registry>,
        sessions: Sessions,
        index: Handle,
        seq: std::cell::Cell<u64>,
    }

    impl World {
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
            let index = Handle::start_with(
                base.join("cache"),
                registry.clone(),
                runner,
                2,
                Duration::from_secs(5),
                Box::new(|_| {}),
            );
            let sessions = Sessions::default();
            sessions.set_index(index.clone());
            World {
                _dir: dir,
                base,
                registry,
                sessions,
                index,
                seq: std::cell::Cell::new(0),
            }
        }

        fn put(&self, rel: &str) {
            let p = self.base.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, color_blocks(16, 16, &[([200, 10, 10, 255], 1.0)])).unwrap();
        }

        /// 像 `open_path` 那样打开一个目录：扫描、登记，事件写进会话快照。
        fn open(&self, rel: &str, recursive: bool) -> u32 {
            self.seq.set(self.seq.get() + 1);
            let (g, _) = self.sessions.begin(self.seq.get()).unwrap();
            let target = resolve_open_target(&self.base.join(rel), recursive).unwrap();
            let (tx, _rx) = std::sync::mpsc::channel();
            self.sessions
                .attach_scoped(g, target.root.clone(), recursive, tx);
            let sink = self.sessions.known_sink();
            session::run(g, &target, &self.registry, &AtomicBool::new(false), &|e| {
                sink.lock().unwrap().apply(&e)
            });
            g
        }

        fn query(&self, generation: u32, q: serde_json::Value) -> SearchQueryResult {
            let mut v = json!({"text": "", "scope": {"kind": "folder"}});
            v.as_object_mut()
                .unwrap()
                .extend(q.as_object().unwrap().clone());
            run_query(
                &self.sessions,
                &self.index,
                serde_json::from_value(v).unwrap(),
                Clock {
                    now_ms: 0,
                    tz_offset_min: 0,
                },
                generation,
            )
        }

        fn names(&self, r: &SearchQueryResult) -> Vec<String> {
            let mut v: Vec<String> = r
                .items
                .iter()
                .map(|s| {
                    let p = self.registry.path(crate::catalog::registry::FileId(s.id));
                    rel(&self.base, &p.unwrap())
                })
                .collect();
            v.sort();
            v
        }
    }

    fn rel(base: &Path, p: &Path) -> String {
        p.strip_prefix(base)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/")
    }

    #[test]
    fn search_query_root_inside_a_library_returns_only_that_subfolder() {
        let w = World::new();
        for f in [
            "lib/top.png",
            "lib/sub/one.png",
            "lib/sub/deep/two.png",
            "lib/other/three.png",
        ] {
            w.put(f);
        }
        w.index.libraries(vec![LibRoot {
            id: 1,
            uid: "L1".into(),
            root: w.base.join("lib"),
            online: true,
        }]);
        let end = std::time::Instant::now() + Duration::from_secs(20);
        while w.index.status().total < 4 {
            assert!(std::time::Instant::now() < end, "素材库没列出来");
            std::thread::sleep(Duration::from_millis(10));
        }
        let g = w.open("lib/sub", true);
        let r = w.query(g, json!({"text": "png"}));
        assert_eq!(w.names(&r), ["lib/sub/deep/two.png", "lib/sub/one.png"]);
        assert_eq!(r.offline, 0);
        // 不含子目录：只要根的直接下级。
        let g = w.open("lib/sub", false);
        let r = w.query(g, json!({"text": "png"}));
        assert_eq!(w.names(&r), ["lib/sub/one.png"]);
    }

    #[test]
    fn search_query_in_a_plain_folder_finds_names_at_once() {
        let w = World::new();
        w.put("plain/cat.png");
        w.put("plain/dog.png");
        let g = w.open("plain", true);
        let r = w.query(g, json!({"text": "cat"}));
        assert_eq!(w.names(&r), ["plain/cat.png"]);
    }

    #[test]
    fn search_query_with_a_stale_generation_is_empty() {
        let w = World::new();
        w.put("plain/cat.png");
        let old = w.open("plain", true);
        let r = w.query(old, json!({"text": "cat"}));
        assert_eq!(r.items.len(), 1);
        let new = w.open("plain", true);
        assert_ne!(old, new);
        assert_eq!(
            w.query(old, json!({"text": "cat"})),
            SearchQueryResult::default()
        );
        assert_eq!(w.query(new, json!({"text": "cat"})).items.len(), 1);
    }

    #[test]
    fn search_query_result_serializes_in_camel_case() {
        let r = SearchQueryResult {
            items: vec![ScoredId { id: 3, score: 9 }],
            pending: 1,
            offline: 2,
        };
        assert_eq!(
            serde_json::to_string(&r).unwrap(),
            r#"{"items":[{"id":3,"score":9}],"pending":1,"offline":2}"#
        );
        let c: ClockArg = serde_json::from_str(r#"{"nowMs":5,"tzOffsetMin":480}"#).unwrap();
        assert_eq!((c.now_ms, c.tz_offset_min), (5, 480));
    }

    /// 5 万条已知条目、快照不变时反复查文件名：取中位数，目标 ≤ 200 ms。
    /// `cargo test --release -p glance search_query_timing_50k -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn search_query_timing_50k() {
        use crate::catalog::events::{CatalogEvent, Entry};
        use crate::search::build::{Gone, MetaOut};
        use crate::search::model::{Rec, Stage};
        let dir = tempfile::tempdir().unwrap();
        let base = std::fs::canonicalize(dir.path()).unwrap();
        let root = base.join("plain");
        std::fs::create_dir_all(&root).unwrap();
        let registry = Arc::new(Registry::default());
        // 不碰磁盘：元数据一律“读不出”（大小、修改时间与条目一致），不派特征任务。
        let runner = Runner {
            meta: Box::new(|_| {
                let mut rec = Rec::listed("", 1, 1);
                rec.stage = Stage::Unreadable;
                Ok(MetaOut {
                    rec,
                    prompt: None,
                    camera: None,
                })
            }),
            features: Box::new(|_| Err(Gone)),
            gate: Decoder::SYSTEM.gate,
        };
        let index = Handle::start_with(
            base.join("cache"),
            registry.clone(),
            runner,
            2,
            Duration::from_secs(5),
            Box::new(|_| {}),
        );
        let sessions = Sessions::default();
        sessions.note(1);
        let (g, _) = sessions.begin(1).unwrap();
        let (tx, _rx) = std::sync::mpsc::channel();
        sessions.attach_scoped(g, root.clone(), true, tx);
        let entries: Vec<Entry> = (0..50_000u32)
            .map(|i| {
                let rel = format!("第{}组/图片_{:05}.png", i / 500, i);
                let id = registry.register(&root.join(&rel)).0;
                Entry {
                    id,
                    rel_path: rel,
                    size: 1,
                    mtime_ms: 1,
                    score: None,
                    dup: None,
                }
            })
            .collect();
        sessions
            .known_sink()
            .lock()
            .unwrap()
            .apply(&CatalogEvent::Batch {
                generation: g,
                entries,
            });
        let q = || {
            serde_json::from_value::<SearchQuery>(
                json!({"text": "图片_1234", "scope": {"kind": "folder"}}),
            )
            .unwrap()
        };
        let clock = Clock {
            now_ms: 0,
            tz_offset_min: 0,
        };
        let t0 = std::time::Instant::now();
        let first = run_query(&sessions, &index, q(), clock, g);
        let first_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert!(!first.items.is_empty());
        let mut runs = Vec::new();
        for _ in 0..15 {
            let t0 = std::time::Instant::now();
            let r = run_query(&sessions, &index, q(), clock, g);
            runs.push(t0.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(r.items.len(), first.items.len());
        }
        runs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let median = runs[runs.len() / 2];
        println!(
            "search_query_timing_50k: 首次（含核对）{first_ms:.1} ms；之后中位数 {median:.1} ms {runs:?}"
        );
        assert!(median <= 200.0, "中位数 {median:.1} ms");
    }
}
