//! 搜索的前端命令（设计 9.1 原地过滤、9.2 搜索会话）。

use super::dup::{self, DupMode, DupState};
use super::events::{IndexStatus, SmartCount};
use super::probe::{self, Facets, FeatureInfo, ProbeError, ProbeOk, ProbeStore, SimilarResolver};
use super::query::{Clock, Scope, SearchQuery, SimilarCond, SimilarTarget};
use super::session;
use super::smart::{self, SmartFolder, SmartStore};
use super::worker::{Handle, KnownFn, QueryReq, ResolvedScope};
use crate::catalog::events::{CatalogEvent, OpenError, RootInfo, RootKind};
use crate::catalog::registry::{FileId, Registry};
use crate::catalog::session::Sessions;
use crate::clip::SystemClip;
use crate::decode::Decoder;
use crate::library::model::LibraryId;
use crate::thumbs::ThumbCache;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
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
        let resolver = app.state::<Arc<SimilarResolver>>();
        run_query(
            &app.state::<Sessions>(),
            &app.state::<Handle>(),
            query,
            clock.into(),
            generation,
            &|c| resolver.resolve(c),
        )
    })
    .await
    .unwrap_or_default()
}

/// [`search_query`] 的主体（不依赖 Tauri）。`similar` 把查询里的相似条件换成参照图的特征，
/// 取不到参照图时返回空结果（宁可不给结果也不给不相干的结果）。
pub(crate) fn run_query(
    sessions: &Sessions,
    index: &Handle,
    query: SearchQuery,
    clock: Clock,
    generation: u32,
    similar: &dyn Fn(&SimilarCond) -> Option<SimilarTarget>,
) -> SearchQueryResult {
    // 先定范围（懒建的文件夹索引在这里读入），再求参照图：参照图才找得到自己所在的索引。
    let Some(scope) = folder_scope(sessions, index, generation) else {
        return SearchQueryResult::default();
    };
    let target = match &query.similar {
        None => None,
        Some(c) => match similar(c) {
            Some(t) => Some(t),
            None => return SearchQueryResult::default(),
        },
    };
    let resp = index.query(QueryReq {
        query,
        clock,
        scope,
        similar: target,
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

/// 当前目录会话（`generation`）的“当前文件夹”范围；会话已换时 `None`。
fn folder_scope(sessions: &Sessions, index: &Handle, generation: u32) -> Option<ResolvedScope> {
    let (root, recursive, version) = sessions.known_head(generation)?;
    // 快照只在索引线程要核对时才复制（版本变了、根不在素材库里）。
    let sink = sessions.known_sink();
    let known: KnownFn = Box::new(move || {
        sink.lock()
            .unwrap_or_else(|e| e.into_inner())
            .items_of(generation)
    });
    Some(index.folder_scope(generation, root, recursive, version, known))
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
        similar: {
            let r = app.state::<Arc<SimilarResolver>>().inner().clone();
            Arc::new(move |c| r.resolve(c))
        },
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

/// 索引里这张图的主色与透明占比；索引里还没有特征（没建到、读不出、不在任何索引里）时 `None`。
#[tauri::command]
pub async fn search_features(id: FileId, app: tauri::AppHandle) -> Option<FeatureInfo> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = app.state::<Arc<Registry>>().path(id)?;
        let (_, rec) = app.state::<Handle>().rec_of(path)?;
        probe::features_of(&rec)
    })
    .await
    .ok()
    .flatten()
}

/// 筛选弹层的可选项：查询范围里出现过的格式、相机、来源网站，带张数（只用 `scope`）。
/// 范围是“当前文件夹”时 `generation` 不是当前目录会话则为空。
#[tauri::command]
pub async fn search_facets(query: SearchQuery, generation: u32, app: tauri::AppHandle) -> Facets {
    tauri::async_runtime::spawn_blocking(move || {
        let libs = lib_uids(&app.state::<crate::library::Handle>().session_libs());
        run_facets(
            &app.state::<Sessions>(),
            &app.state::<Handle>(),
            &libs,
            &query.scope,
            generation,
        )
    })
    .await
    .unwrap_or_default()
}

fn lib_uids(libs: &[crate::library::LibraryRoot]) -> HashMap<u32, String> {
    libs.iter().map(|l| (l.id.0, l.uid.clone())).collect()
}

/// [`search_facets`] 的主体（不依赖 Tauri）。
pub(crate) fn run_facets(
    sessions: &Sessions,
    index: &Handle,
    libs: &HashMap<u32, String>,
    scope: &Scope,
    generation: u32,
) -> Facets {
    let resolved = match scope {
        Scope::Folder => folder_scope(sessions, index, generation),
        _ => Some(smart::resolve(scope, libs, |u| index.libs_scope(u))),
    };
    resolved.map_or_else(Facets::default, |s| index.facets(s))
}

/// 吸管：图上 (x, y)（占缩略图的比例 0..1）处的颜色 `#RRGGBB`；先读 320 档缩略图缓存，
/// 没有就现解一张小图。该点透明或读不出时 `None`。
#[tauri::command]
pub async fn search_pick(id: FileId, x: f32, y: f32, app: tauri::AppHandle) -> Option<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = app.state::<Arc<Registry>>().path(id)?;
        let cache = ThumbCache::new(app.path().app_cache_dir().ok()?.join("thumbs"));
        probe::pick_at(&path, &cache, Decoder::SYSTEM, x, y)
    })
    .await
    .ok()
    .flatten()
}

/// 拖到搜索框的文件：只在内存里算特征（至多留最近 4 个），不写盘、不复制。
/// `path` 是系统拖放交来的绝对路径，原样使用，不持久化。
#[tauri::command]
pub async fn search_probe_path(path: String, app: tauri::AppHandle) -> Result<ProbeOk, ProbeError> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = PathBuf::from(path);
        if !path.is_absolute() {
            return Err(ProbeError::Unreadable);
        }
        probe::probe_path(&app.state::<Arc<ProbeStore>>(), &path, Decoder::SYSTEM)
    })
    .await
    .map_err(|_| ProbeError::Unreadable)?
}

/// 用剪贴板里的图查相似：用户点击时读一次剪贴板（第一个图片文件，否则位图），其余同 [`search_probe_path`]。
#[tauri::command]
pub async fn search_probe_clipboard(app: tauri::AppHandle) -> Result<ProbeOk, ProbeError> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut clip = SystemClip::open().ok_or(ProbeError::Unreadable)?;
        probe::probe_clipboard(&app.state::<Arc<ProbeStore>>(), &mut clip, Decoder::SYSTEM)
    })
    .await
    .map_err(|_| ProbeError::Unreadable)?
}

/// 索引的概况（设置里“索引”一组）。
#[tauri::command]
pub async fn index_status(app: tauri::AppHandle) -> IndexStatus {
    tauri::async_runtime::spawn_blocking(move || app.state::<Handle>().status())
        .await
        .unwrap_or_default()
}

/// 清掉各素材库的索引并重建（不改任何图片与标注）。
#[tauri::command]
pub async fn index_rebuild(app: tauri::AppHandle) {
    let _ = tauri::async_runtime::spawn_blocking(move || app.state::<Handle>().rebuild()).await;
}

/// 在工作线程上跑智能文件夹清单的读写（会写配置文件）。`f` 另收当次的素材库清单：
/// 存盘时把库编号换成 `uid`、发回前端时换回编号。
async fn smart_blocking<T: Send + 'static>(
    app: tauri::AppHandle,
    f: impl FnOnce(&SmartStore, &[crate::library::LibraryRoot]) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let libs = app.state::<crate::library::Handle>().session_libs();
        f(&app.state::<Arc<SmartStore>>(), &libs)
    })
    .await
    .map_err(|_| "failed".to_string())?
}

fn uid_ids(libs: &[crate::library::LibraryRoot]) -> HashMap<String, u32> {
    libs.iter().map(|l| (l.uid.clone(), l.id.0)).collect()
}

/// 智能文件夹最近一次算出的计数；第一次算出之前为空（之后到的 `smartCounts` 事件会补上）。
#[tauri::command]
pub async fn smart_counts(app: tauri::AppHandle) -> Vec<SmartCount> {
    app.state::<Handle>().smart_counts()
}

/// 范围里的库按 `uid` 换成当次的编号；库已不在清单里的 `missing` 为真。
#[tauri::command]
pub async fn smart_list(app: tauri::AppHandle) -> Result<Vec<SmartFolder>, String> {
    smart_blocking(app, |s, libs| {
        let ids = uid_ids(libs);
        Ok(s.list().iter().map(|f| f.to_wire(&ids)).collect())
    })
    .await
}

/// 名字 trim 后 1 到 64 字，否则 `Err("badName")`；带相似条件或范围是“当前文件夹”的
/// `Err("notSavable")`，范围里的库不在清单里 `Err("notFound")`（见 [`smart::to_saved`]）。
#[tauri::command]
pub async fn smart_save(
    name: String,
    query: SearchQuery,
    app: tauri::AppHandle,
) -> Result<SmartFolder, String> {
    smart_blocking(app, move |s, libs| {
        let (scope, query) = smart::to_saved(query, &lib_uids(libs))?;
        Ok(s.add(&name, scope, query)?.to_wire(&uid_ids(libs)))
    })
    .await
}

/// 拒绝的情形同 [`smart_save`]。
#[tauri::command]
pub async fn smart_update(
    id: u32,
    query: SearchQuery,
    app: tauri::AppHandle,
) -> Result<(), String> {
    smart_blocking(app, move |s, libs| {
        let (scope, query) = smart::to_saved(query, &lib_uids(libs))?;
        s.update(id, scope, query)
    })
    .await
}

#[tauri::command]
pub async fn smart_rename(id: u32, name: String, app: tauri::AppHandle) -> Result<(), String> {
    smart_blocking(app, move |s, _| s.rename(id, &name)).await
}

#[tauri::command]
pub async fn smart_delete(id: u32, app: tauri::AppHandle) -> Result<(), String> {
    smart_blocking(app, move |s, _| s.delete(id)).await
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
        probes: Arc<ProbeStore>,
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
                probes: Arc::new(ProbeStore::default()),
                seq: std::cell::Cell::new(0),
            }
        }

        fn resolver(&self) -> SimilarResolver {
            SimilarResolver {
                registry: self.registry.clone(),
                index: self.index.clone(),
                probes: self.probes.clone(),
                decoder: Decoder::SYSTEM,
            }
        }

        /// 把 `lib` 登记成素材库并等特征建完。
        fn library(&self, rel: &str, id: u32) {
            self.index.libraries(vec![LibRoot {
                id,
                uid: format!("L{id}"),
                root: self.base.join(rel),
                online: true,
            }]);
            let end = std::time::Instant::now() + Duration::from_secs(30);
            loop {
                let st = self.index.status();
                if st.total > 0 && st.indexed == st.total {
                    break;
                }
                assert!(std::time::Instant::now() < end, "索引没建完 {st:?}");
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        fn put_png(&self, rel: &str, bytes: &[u8]) {
            let p = self.base.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, bytes).unwrap();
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
                &|c| self.resolver().resolve(c),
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

    fn blocks(colors: &[([u8; 4], f32)]) -> Vec<u8> {
        color_blocks(64, 48, colors)
    }

    fn red_blue_green() -> Vec<u8> {
        blocks(&[
            ([200, 20, 20, 255], 0.5),
            ([20, 20, 200, 255], 0.3),
            ([20, 200, 20, 255], 0.2),
        ])
    }

    fn similar_world() -> World {
        let w = World::new();
        w.put_png("lib/base.png", &red_blue_green());
        w.put_png(
            "lib/other1.png",
            &blocks(&[([240, 240, 20, 255], 0.8), ([20, 20, 20, 255], 0.2)]),
        );
        w.put_png(
            "lib/other2.png",
            &blocks(&[([20, 200, 200, 255], 0.2), ([200, 20, 200, 255], 0.8)]),
        );
        w.library("lib", 1);
        w
    }

    #[test]
    fn similar_by_probe_finds_the_same_image_first_and_writes_nothing() {
        let w = similar_world();
        // 库外的一份同样的图（外部图）。
        w.put_png("outside/底图.png", &red_blue_green());
        let before: Vec<_> = std::fs::read_dir(w.base.join("outside"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        let ok = probe::probe_path(&w.probes, &w.base.join("outside/底图.png"), Decoder::SYSTEM)
            .unwrap();
        let g = w.open("lib", true);
        let r = w.query(
            g,
            json!({"similar": {"probe": ok.probe, "label": ok.label}}),
        );
        let first = r.items.first().expect("有结果");
        let path = w
            .registry
            .path(crate::catalog::registry::FileId(first.id))
            .unwrap();
        assert_eq!(rel(&w.base, &path), "lib/base.png");
        let after: Vec<_> = std::fs::read_dir(w.base.join("outside"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(before, after);
    }

    #[test]
    fn similar_by_id_excludes_the_reference_itself() {
        let w = World::new();
        w.put_png("lib/base.png", &red_blue_green());
        w.put_png("lib/copy.png", &red_blue_green());
        w.put_png(
            "lib/other1.png",
            &blocks(&[([240, 240, 20, 255], 0.8), ([20, 20, 20, 255], 0.2)]),
        );
        w.library("lib", 1);
        let g = w.open("lib", true);
        let id = w.registry.register(&w.base.join("lib/base.png"));
        let r = w.query(g, json!({"similar": {"id": id.0, "label": "base.png"}}));
        let names = w.names(&r);
        assert!(!names.contains(&"lib/base.png".to_string()), "{names:?}");
        let top = w
            .registry
            .path(crate::catalog::registry::FileId(r.items[0].id))
            .unwrap();
        assert_eq!(rel(&w.base, &top), "lib/copy.png");
    }

    #[test]
    fn similar_by_id_computes_features_when_not_indexed_yet() {
        // 参照图不在任何索引里（一个没有素材库的文件夹）：现算。
        let w = World::new();
        w.put_png("plain/a.png", &red_blue_green());
        w.put_png(
            "plain/b.png",
            &blocks(&[([240, 240, 20, 255], 0.8), ([20, 20, 20, 255], 0.2)]),
        );
        let g = w.open("plain", true);
        let id = w.registry.register(&w.base.join("plain/a.png"));
        let t = w
            .resolver()
            .resolve(&SimilarCond::Id {
                id,
                label: "a".into(),
            })
            .expect("现算出特征");
        assert!((t.aspect - 64.0 / 48.0).abs() < 0.05);
        // 等 Dir 索引把特征建好后再查：结果不含参照图自己。
        let end = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            let r = w.query(g, json!({"similar": {"id": id.0, "label": "a"}}));
            if r.pending == 0 {
                assert!(!w.names(&r).contains(&"plain/a.png".to_string()));
                break;
            }
            assert!(std::time::Instant::now() < end, "特征没建完");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn similar_by_id_after_revisiting_a_plain_folder_excludes_the_reference() {
        // 文件夹 plain 的索引（特征已齐）已写盘，之后又看了别的文件夹把它挤出内存；
        // 回到 plain 后的第一个动作就是查相似：参照图自己不能排第 1。
        let w = World::new();
        // 索引目录的上级要在，懒建索引才会写盘。
        std::fs::create_dir_all(w.base.join("cache")).unwrap();
        w.put_png("plain/a.png", &red_blue_green());
        w.put_png(
            "plain/b.png",
            &blocks(&[([240, 240, 20, 255], 0.8), ([20, 20, 20, 255], 0.2)]),
        );
        w.put_png("other/c.png", &red_blue_green());
        let g = w.open("plain", true);
        let end = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            let r = w.query(g, json!({"text": "png", "colors": [{"target": {"hex": "#c81414"}, "closeness": 0.5, "minShare": 0.1}]}));
            if r.pending == 0 {
                break;
            }
            assert!(std::time::Instant::now() < end, "特征没建完");
            std::thread::sleep(Duration::from_millis(20));
        }
        w.index.flush(Duration::from_secs(10));
        let g2 = w.open("other", true);
        let _ = w.query(g2, json!({"text": "png"}));
        let g3 = w.open("plain", true);
        let id = w.registry.register(&w.base.join("plain/a.png"));
        // 第一次查询就是相似查询，不先等任何东西。
        let r = w.query(g3, json!({"similar": {"id": id.0, "label": "a.png"}}));
        assert!(
            !w.names(&r).contains(&"plain/a.png".to_string()),
            "参照图排进了结果：{:?}",
            w.names(&r)
        );
    }

    #[test]
    fn similar_by_id_keeps_same_relative_path_images_of_other_libraries() {
        let w = World::new();
        let same = red_blue_green();
        let other = blocks(&[([240, 240, 20, 255], 0.8), ([20, 20, 20, 255], 0.2)]);
        w.put_png("root/one/same.png", &same);
        w.put_png("root/one/other.png", &other);
        w.put_png("root/two/same.png", &same);
        w.put_png("root/two/other.png", &other);
        w.index.libraries(
            [("root/one", 1), ("root/two", 2)]
                .iter()
                .map(|(d, id)| LibRoot {
                    id: *id,
                    uid: format!("L{id}"),
                    root: w.base.join(d),
                    online: true,
                })
                .collect(),
        );
        let end = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            let st = w.index.status();
            if st.total == 4 && st.indexed == 4 {
                break;
            }
            assert!(std::time::Instant::now() < end, "索引没建完 {st:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
        let g = w.open("root", true);
        let id = w.registry.register(&w.base.join("root/one/same.png"));
        // 文件夹 root 里嵌着两个素材库：两个库索引都在范围里，相对路径都是 same.png。
        let r = w.query(g, json!({"similar": {"id": id.0, "label": "same.png"}}));
        let names = w.names(&r);
        assert!(
            names.contains(&"root/two/same.png".to_string()),
            "{names:?}"
        );
        assert!(
            !names.contains(&"root/one/same.png".to_string()),
            "{names:?}"
        );
    }

    #[test]
    fn similar_with_a_lost_reference_gives_nothing() {
        let w = similar_world();
        let g = w.open("lib", true);
        let r = w.query(g, json!({"similar": {"probe": 99, "label": "x"}}));
        assert_eq!(r, SearchQueryResult::default());
    }

    #[test]
    fn facets_count_formats_in_each_scope() {
        let w = World::new();
        w.put_png("lib/a.png", &red_blue_green());
        w.put_png("lib/sub/b.png", &red_blue_green());
        w.put_png("plain/c.png", &red_blue_green());
        w.library("lib", 1);
        let libs: HashMap<u32, String> = [(1, "L1".to_string())].into();
        let count = |f: &Facets| {
            f.formats
                .iter()
                .map(|x| (x.key.clone(), x.count))
                .collect::<Vec<_>>()
        };
        let g = w.open("lib", true);
        let sc = |v: serde_json::Value| serde_json::from_value::<Scope>(v).unwrap();
        let all = run_facets(&w.sessions, &w.index, &libs, &sc(json!({"kind": "all"})), g);
        assert_eq!(count(&all), [("png".to_string(), 2)]);
        let dir = run_facets(
            &w.sessions,
            &w.index,
            &libs,
            &sc(json!({"kind": "lib", "id": 1, "dir": "sub"})),
            g,
        );
        assert_eq!(count(&dir), [("png".to_string(), 1)]);
        // 当前文件夹：范围是会话的根（含子目录）。
        let folder = run_facets(&w.sessions, &w.index, &libs, &Scope::Folder, g);
        assert_eq!(count(&folder), [("png".to_string(), 2)]);
        // 会话已换：空。
        let g2 = w.open("plain", true);
        assert_ne!(g, g2);
        assert_eq!(
            run_facets(&w.sessions, &w.index, &libs, &Scope::Folder, g),
            Facets::default()
        );
        // 库不在清单里：空。
        let gone = sc(json!({"kind": "lib", "id": 9}));
        assert_eq!(
            run_facets(&w.sessions, &w.index, &libs, &gone, g2),
            Facets::default()
        );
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
        let first = run_query(&sessions, &index, q(), clock, g, &|_| None);
        let first_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert!(!first.items.is_empty());
        let mut runs = Vec::new();
        for _ in 0..15 {
            let t0 = std::time::Instant::now();
            let r = run_query(&sessions, &index, q(), clock, g, &|_| None);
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
