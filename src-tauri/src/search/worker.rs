//! 索引线程 `glance-index` 与对外的 `Handle`（设计 5、6.4）。
//!
//! 索引线程持有各根（每个素材库一份）的 `Index`，收消息：库清单、聚焦、查询、写盘、重建，
//! 以及列目录线程与工作线程交回的结果。它自己不读图片、不解码：读文件头与解小图都在
//! `glance-index-N` 工作线程里，列目录在临时的 `glance-index-scan` 线程里。
//!
//! 队列分两段：全部根的元数据任务都做完（含在途的）才派特征任务；每段里聚焦的根排在前面。
//! 记录 `Listed` →（元数据）`Meta` / `Unreadable` →（特征）`Featured` / `Unreadable`；
//! 读不出的记录只有大小或修改时间变了才会重新入队。

use super::build::{self, FeatOut, Gone, Job, JobOut, MetaOut};
use super::events::{IndexStatus, SearchEvent, SmartCount};
use super::mirror::{AnnotLite, Mirror};
use super::model::{Index, Rec, RootKind, Stage};
use super::probe::{self, Facets};
use super::query::{self, Clock, Hit, SIMILAR_LIMIT, SearchQuery, SimilarTarget};
use super::smart::{self, SavedFolder, SmartFolder};
use super::store;
use super::watch::{self, LibWatch, Sinks, WatchMode};
use crate::catalog::reconcile::FsHint;
use crate::catalog::registry::{FileId, Registry};
use crate::catalog::scan::{self, stamp_of};
use crate::decode::{Decoder, Gate};
use crate::library::paths;
use crate::state::settings::DEFAULT_BATCH_DIR;
use crate::thumbs::ThumbCache;
use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 非素材库文件夹的懒建索引最多留这么多份（按最后使用时间）。
pub const DIR_KEEP: usize = 8;
/// 有改动后多久写盘（从第一处改动算起，期间的改动并进同一次）。
const SAVE_DELAY: Duration = Duration::from_secs(5);
/// 进度事件的最小间隔。
const PROGRESS_EVERY: Duration = Duration::from_millis(500);
/// `Changed` 事件的防抖（从第一处改动算起）。
const CHANGED_DELAY: Duration = Duration::from_millis(300);
/// 监听失败的素材库整棵核对一次的间隔。
pub const UNWATCHED_RESCAN: Duration = Duration::from_secs(60);
/// 没有待办的定时事时，收消息最多等这么久。
const IDLE_WAIT: Duration = Duration::from_secs(3600);

pub type Emit = Box<dyn Fn(SearchEvent) + Send + Sync>;

/// 一个素材库：`uid`、根目录、是否在线（离线的不列目录、不建、查询时计入 `offline`）。
#[derive(Clone, Debug, PartialEq)]
pub struct LibRoot {
    /// 素材库编号（`LibraryId.0`）：智能文件夹的范围按它认库。
    pub id: u32,
    pub uid: String,
    pub root: PathBuf,
    pub online: bool,
}

/// 查询范围：每项是（根序号，目录前缀，排除的子树）；`direct`：只要前缀（没有前缀时是根）的直接下级。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ResolvedScope {
    pub roots: Vec<(usize, Option<String>, Vec<String>)>,
    pub direct: bool,
}

/// 取目录会话的条目快照（绝对路径）；会话已换时 `None`。只在需要核对时才调用。
pub type KnownFn = Box<dyn FnOnce() -> Option<KnownItems> + Send>;

/// 目录会话已知的一个条目的属性（懒建索引时直接填进记录）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EntryMeta {
    pub size: u64,
    pub mtime_ms: i64,
    pub w: u32,
    pub h: u32,
    pub shot_ms: Option<i64>,
}

/// 目录会话的条目快照（绝对路径）；`complete` 为假时扫描还没完成，只是已扫到的一部分。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KnownItems {
    pub items: Vec<(FileId, PathBuf, EntryMeta)>,
    pub complete: bool,
}

/// `similar`：相似查询的参照图（与 `query.similar` 要一致，见 `query::compile_with`）。
pub struct QueryReq {
    pub query: SearchQuery,
    pub clock: Clock,
    pub scope: ResolvedScope,
    pub similar: Option<SimilarTarget>,
}

#[derive(Debug, Default, PartialEq)]
pub struct QueryResp {
    /// （文件，分数），已按相关度（相似时按距离）排好。
    pub hits: Vec<(FileId, u32)>,
    /// 范围里还没建到能判断这些条件的张数。
    pub pending: u32,
    /// 范围里离线的素材库数。
    pub offline: u32,
}

/// 搜索会话（`search::session`）的一次求值：`keep` 是上一次结果里的（库 `uid`，库内相对路径），
/// `since` 是上一次回信的 `cursor`（改名记录从它之后算）。
pub struct SessionReq {
    pub query: QueryReq,
    pub keep: Vec<(String, String)>,
    pub since: u64,
    /// 只核对 `keep`、不求命中（查重结果是一次快照，不随索引重算）。
    pub fixed: bool,
}

/// 查重用的一个素材库的记录快照：库根、全部记录与此刻的改名游标（作搜索会话的第一个 `since`）。
pub struct DupSnapshot {
    pub root: PathBuf,
    pub recs: Vec<Rec>,
    pub cursor: u64,
}

/// 一条索引记录在搜索会话里要用的样子。
#[derive(Clone, Debug, PartialEq)]
pub struct SessionRow {
    pub uid: String,
    pub rel: String,
    pub path: PathBuf,
    pub size: u64,
    pub mtime_ms: i64,
    /// 0 = 还不知道。
    pub w: u32,
    pub h: u32,
    pub shot_ms: Option<i64>,
}

#[derive(Debug, Default, PartialEq)]
pub struct SessionResp {
    /// 命中的记录与分数，已排好。
    pub hits: Vec<(SessionRow, u32)>,
    /// 与 `keep` 一一对应：跟上其间的改名后，文件仍在索引里、仍在范围里（库在线）时是它现在的样子。
    pub kept: Vec<Option<SessionRow>>,
    pub pending: u32,
    pub offline: u32,
    /// 下一次求值的 `since`。
    pub cursor: u64,
}

/// 改名记录最多留这么多条（更早的丢掉：会话里来不及跟上的改名退化成移出再加入）。
const RENAME_LOG: usize = 8192;

type MetaFn = dyn Fn(&Path) -> Result<MetaOut, Gone> + Send + Sync;
type FeatFn = dyn Fn(&Path) -> Result<FeatOut, Gone> + Send + Sync;

/// 工作线程执行任务的方式；正式构建是 `build::run_meta` 与 `build::run_features`，测试可替换。
pub(crate) struct Runner {
    pub meta: Box<MetaFn>,
    pub features: Box<FeatFn>,
    /// 显示通道的闸门：工作线程取任务前等它空闲。
    pub gate: &'static Gate,
}

enum Msg {
    Libraries(Vec<LibRoot>),
    Mirror(Mirror),
    Focus(Vec<PathBuf>),
    OutputDir(String),
    Flush(Sender<()>),
    Rebuild,
    /// 智能文件夹的全量清单（变了就发 `SmartFolders` 并重算计数）。
    SmartFolders(Vec<SavedFolder>),
    /// 前端最近一次给的时区偏移（分钟，当地比 UTC 快）。
    SmartTz(i32),
    /// 最近一次算出的计数（还没算过时为空）。
    SmartCountsGet(Sender<Vec<SmartCount>>),
    /// 测试用：智能文件夹计数的防抖时长。
    #[cfg(test)]
    SmartDelay(Duration),
    /// 文件操作之后的提示与监听器去抖后的提示（绝对路径）。
    Hints(Vec<FsHint>),
    /// 某个根的监听器启动好了或没启动成；`wgen` 对不上（根已换、已重新启动）的作废。
    WatchStarted {
        slot: usize,
        wgen: u64,
        ok: bool,
    },
    /// 监听器运行中报错：当作监听失败，整棵核对。
    WatchLost {
        slot: usize,
        wgen: u64,
    },
    Query(Box<QueryReq>, Sender<QueryResp>),
    Session(Box<SessionReq>, Sender<SessionResp>),
    Status(Sender<IndexStatus>),
    RecOf(PathBuf, Sender<Option<(PathBuf, Rec)>>),
    Facets(ResolvedScope, Sender<Facets>),
    DupSnapshot(String, Sender<Option<DupSnapshot>>),
    /// 查重算出的内容哈希：（相对路径，大小，修改时间，哈希）。
    SetBlakes(String, Vec<(String, u64, i64, [u8; 16])>),
    LibScope(Option<Vec<String>>, Sender<ResolvedScope>),
    FolderScope {
        generation: u32,
        root: PathBuf,
        recursive: bool,
        version: u64,
        known: KnownFn,
        reply: Sender<ResolvedScope>,
    },
    /// 列目录的结果：（相对路径，大小，修改时间）；根目录不在时为 `None`。
    Listed {
        slot: usize,
        epoch: u64,
        /// 这个根的第几次列目录：比最近一次早的结果作废。
        seq: u64,
        entries: Option<Vec<(String, u64, i64)>>,
    },
    Done {
        epoch: u64,
        meta: bool,
        out: JobOut,
    },
    /// 写盘后退出，退出前回信。
    Quit(Sender<()>),
    /// 测试用：让索引线程在处理消息时 panic。
    #[cfg(test)]
    Panic,
    /// 测试用：取某个库的全部记录。
    #[cfg(test)]
    Dump(String, Sender<Vec<Rec>>),
}

#[derive(Clone, Copy)]
struct Opts {
    save_delay: Duration,
    watch: WatchMode,
    unwatched_rescan: Duration,
    lister: ListFn,
}

/// 最后一个 `Handle` 离开时让索引线程写盘并退出（工作线程随之退出）。
struct Life {
    tx: Sender<Msg>,
    _keep: Option<Box<dyn std::any::Any + Send + Sync>>,
}

/// 等索引线程写完盘的上限。
const QUIT_WAIT: Duration = Duration::from_secs(5);

impl Drop for Life {
    fn drop(&mut self) {
        // 等线程写完再放掉 `_keep`（测试的临时目录），免得它往已删的目录里写。
        let (atx, arx) = mpsc::channel();
        if self.tx.send(Msg::Quit(atx)).is_ok() {
            let _ = arx.recv_timeout(QUIT_WAIT);
        }
    }
}

/// 索引线程的入口；Tauri 托管它。
#[derive(Clone)]
pub struct Handle {
    tx: Sender<Msg>,
    _life: Arc<Life>,
}

impl Handle {
    /// 起索引线程与 `clamp(核数 / 2, 2, 4)` 条工作线程。之后由 `libraries` 交来素材库清单才开始建。
    pub fn start(
        cache_dir: PathBuf,
        registry: Arc<Registry>,
        thumbs: ThumbCache,
        emit: Emit,
    ) -> Handle {
        let runner = Runner {
            meta: Box::new(build::run_meta),
            features: Box::new(move |p| build::run_features(p, &thumbs, Decoder::SYSTEM)),
            gate: Decoder::SYSTEM.gate,
        };
        let workers = std::thread::available_parallelism()
            .map_or(2, |n| n.get() / 2)
            .clamp(2, 4);
        Self::start_full(
            cache_dir,
            registry,
            runner,
            workers,
            SAVE_DELAY,
            WatchMode::Real,
            UNWATCHED_RESCAN,
            emit,
        )
    }

    /// 与 [`Handle::start`] 相同，只是监听的方式可选（集成测试用 `Off`，免得真实文件事件扰乱计数）。
    pub fn start_with_watch(
        cache_dir: PathBuf,
        registry: Arc<Registry>,
        thumbs: ThumbCache,
        watch: WatchMode,
        emit: Emit,
    ) -> Handle {
        let runner = Runner {
            meta: Box::new(build::run_meta),
            features: Box::new(move |p| build::run_features(p, &thumbs, Decoder::SYSTEM)),
            gate: Decoder::SYSTEM.gate,
        };
        Self::start_full(
            cache_dir,
            registry,
            runner,
            2,
            SAVE_DELAY,
            watch,
            UNWATCHED_RESCAN,
            emit,
        )
    }

    /// `save_delay`：有改动后多久写盘（正式为 [`SAVE_DELAY`]，测试可改）。不起监听。
    #[cfg(test)]
    pub(crate) fn start_with(
        cache_dir: PathBuf,
        registry: Arc<Registry>,
        runner: Runner,
        workers: usize,
        save_delay: Duration,
        emit: Emit,
    ) -> Handle {
        Self::start_full(
            cache_dir,
            registry,
            runner,
            workers,
            save_delay,
            WatchMode::Off,
            UNWATCHED_RESCAN,
            emit,
        )
    }

    /// `watch`：监听方式；`unwatched_rescan`：监听失败的库多久整棵核对一次。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start_full(
        cache_dir: PathBuf,
        registry: Arc<Registry>,
        runner: Runner,
        workers: usize,
        save_delay: Duration,
        watch: WatchMode,
        unwatched_rescan: Duration,
        emit: Emit,
    ) -> Handle {
        let opts = Opts {
            save_delay,
            watch,
            unwatched_rescan,
            lister: list,
        };
        Self::spawn(cache_dir, registry, runner, workers, opts, emit, None)
    }

    fn spawn(
        cache_dir: PathBuf,
        registry: Arc<Registry>,
        runner: Runner,
        workers: usize,
        opts: Opts,
        emit: Emit,
        keep: Option<Box<dyn std::any::Any + Send + Sync>>,
    ) -> Handle {
        let (tx, rx) = mpsc::channel();
        let (jtx, jrx) = mpsc::channel::<(u64, Job)>();
        let jrx = Arc::new(Mutex::new(jrx));
        let runner = Arc::new(runner);
        let mut spawned = 0;
        for i in 1..=workers {
            let (jrx, runner, tx) = (jrx.clone(), runner.clone(), tx.clone());
            let ok = std::thread::Builder::new()
                .name(format!("glance-index-{i}"))
                .spawn(move || work(&runner, &jrx, &tx))
                .is_ok();
            spawned += usize::from(ok);
        }
        let ix = Indexer::new(
            store::index_dir(&cache_dir),
            registry,
            emit,
            tx.clone(),
            jtx,
            spawned,
            opts,
        );
        // 起不来时收件口没人收：请求一律得到中性的结果。
        let _ = std::thread::Builder::new()
            .name("glance-index".into())
            .spawn(move || ix.run(rx));
        Handle {
            tx: tx.clone(),
            _life: Arc::new(Life { tx, _keep: keep }),
        }
    }

    /// 测试用：真实的索引线程（临时缓存目录、新注册表、真实执行器），事件记进返回的列表。
    #[cfg(test)]
    pub(crate) fn recording() -> (Handle, Arc<Mutex<Vec<SearchEvent>>>) {
        let dir = tempfile::tempdir().expect("临时目录");
        let events: Arc<Mutex<Vec<SearchEvent>>> = Arc::default();
        let ev = events.clone();
        let thumbs = ThumbCache::new(dir.path().join("thumbs"));
        let runner = Runner {
            meta: Box::new(build::run_meta),
            features: Box::new(move |p| build::run_features(p, &thumbs, Decoder::SYSTEM)),
            gate: Decoder::SYSTEM.gate,
        };
        let h = Self::spawn(
            dir.path().to_path_buf(),
            Arc::new(Registry::default()),
            runner,
            2,
            Opts {
                save_delay: SAVE_DELAY,
                watch: WatchMode::Off,
                unwatched_rescan: UNWATCHED_RESCAN,
                lister: list,
            },
            Box::new(move |e| ev.lock().unwrap().push(e)),
            Some(Box::new(dir)),
        );
        (h, events)
    }

    fn send(&self, msg: Msg) {
        let _ = self.tx.send(msg);
    }

    /// 发消息并等回信；线程已退出时返回 `fallback`。
    fn ask<T>(&self, make: impl FnOnce(Sender<T>) -> Msg, fallback: T) -> T {
        let (rtx, rrx) = mpsc::channel();
        if self.tx.send(make(rtx)).is_err() {
            return fallback;
        }
        rrx.recv().unwrap_or(fallback)
    }

    /// 测试用：让索引线程处理一条会 panic 的消息。
    #[cfg(test)]
    fn panic_for_test(&self) {
        self.send(Msg::Panic);
    }

    /// 测试用：某个库当前的全部记录。
    #[cfg(test)]
    fn dump(&self, uid: &str) -> Vec<Rec> {
        self.ask(|r| Msg::Dump(uid.to_string(), r), Vec::new())
    }

    /// 全量的素材库清单。新的库读入索引文件并（在线时）列目录核对；不在清单里的从内存里拿掉。
    pub fn libraries(&self, libs: Vec<LibRoot>) {
        self.send(Msg::Libraries(libs));
    }

    /// 文件操作与目录会话交来的路径提示（绝对路径）：改名保留特征，新增与变化入元数据队列，
    /// 消失的删掉；不在任何在线素材库里的路径忽略。不等回信。
    pub fn hints(&self, hints: Vec<FsHint>) {
        if !hints.is_empty() {
            self.send(Msg::Hints(hints));
        }
    }

    /// 素材库工作线程交来的标注镜像（全量、增量、库移除）。不等回信。
    pub fn mirror(&self, m: Mirror) {
        self.send(Msg::Mirror(m));
    }

    /// 测试用：不起线程，只把收到的消息留在返回的 [`Captured`] 里，供别的模块检查发出了什么。
    #[cfg(test)]
    pub(crate) fn capture() -> (Handle, Captured) {
        let (tx, rx) = mpsc::channel();
        // 收尾用的通道是死的：`Life` 放手时不会等一个没人处理的退出确认。
        let (dead, _) = mpsc::channel();
        let h = Handle {
            tx,
            _life: Arc::new(Life {
                tx: dead,
                _keep: None,
            }),
        };
        (
            h,
            Captured {
                rx: Mutex::new(rx),
                seen: Mutex::default(),
            },
        )
    }

    /// 这些目录所在（或其下）的根的文件排到两段队列各自的前面。
    pub fn focus(&self, roots: Vec<PathBuf>) {
        self.send(Msg::Focus(roots));
    }

    /// 批量输出目录名（设置 `batchOutputDir`）：列目录时跳过任一级叫这个名字的目录，下一次列目录起生效。
    pub fn set_output_dir(&self, name: String) {
        self.send(Msg::OutputDir(name));
    }

    /// 立刻写出有改动的索引，最多等 `timeout`。
    pub fn flush(&self, timeout: Duration) {
        let (rtx, rrx) = mpsc::channel();
        if self.tx.send(Msg::Flush(rtx)).is_ok() {
            let _ = rrx.recv_timeout(timeout);
        }
    }

    /// 清除并重建：删掉索引目录下的全部文件，各根从头建。
    /// 智能文件夹的全量清单；索引线程发 `SmartFolders` 并很快重算一次计数。
    pub fn smart_folders(&self, items: Vec<SavedFolder>) {
        self.send(Msg::SmartFolders(items));
    }

    /// 前端的时区偏移（分钟）：智能文件夹里“今天 / 最近 N 天”按它换算。变了就重算计数。
    pub fn smart_tz(&self, tz_offset_min: i32) {
        self.send(Msg::SmartTz(tz_offset_min));
    }

    /// 智能文件夹最近一次算出的计数；第一次算出之前为空。
    pub fn smart_counts(&self) -> Vec<SmartCount> {
        self.ask(Msg::SmartCountsGet, Vec::new())
    }

    /// 测试用：缩短智能文件夹计数的防抖。
    #[cfg(test)]
    pub(crate) fn set_smart_delay(&self, d: Duration) {
        self.send(Msg::SmartDelay(d));
    }

    pub fn rebuild(&self) {
        self.send(Msg::Rebuild);
    }

    pub fn query(&self, req: QueryReq) -> QueryResp {
        self.ask(|r| Msg::Query(Box::new(req), r), QueryResp::default())
    }

    /// 搜索会话的求值：命中的记录（不登记 `FileId`，由会话自己登记）与上一次结果现在的样子。
    pub fn session_query(&self, req: SessionReq) -> SessionResp {
        self.ask(|r| Msg::Session(Box::new(req), r), SessionResp::default())
    }

    pub fn status(&self) -> IndexStatus {
        self.ask(Msg::Status, IndexStatus::default())
    }

    /// 绝对路径对应的索引记录与它所在索引的根目录（`rel` 是它在该索引里的相对路径）；
    /// 不在任何索引里时 `None`。
    pub fn rec_of(&self, path: PathBuf) -> Option<(PathBuf, Rec)> {
        self.ask(|r| Msg::RecOf(path, r), None)
    }

    /// 范围里各格式、相机、来源网站的出现张数（给筛选弹层的可选项）。
    pub fn facets(&self, scope: ResolvedScope) -> Facets {
        self.ask(|r| Msg::Facets(scope, r), Facets::default())
    }

    /// 查重用：某个在线素材库的全部记录（复制一份）；库不在索引里或离线时 `None`。
    pub fn dup_snapshot(&self, uid: &str) -> Option<DupSnapshot> {
        self.ask(|r| Msg::DupSnapshot(uid.to_string(), r), None)
    }

    /// 查重算出的内容哈希写回索引（记录的大小或修改时间已变的不写）。不等回信。
    pub fn set_blakes(&self, uid: &str, items: Vec<(String, u64, i64, [u8; 16])>) {
        if !items.is_empty() {
            self.send(Msg::SetBlakes(uid.to_string(), items));
        }
    }

    /// “当前文件夹”的查询范围。`known` 是目录会话已有的条目（绝对路径）。
    ///
    /// 根在某个素材库里：该库加目录前缀。否则用这个文件夹的懒建 `Dir` 索引（内存里只留当前这一份，
    /// 用 `known` 核对：新的与大小或修改时间变了的填成 `Listed`（带上已知的尺寸与拍摄时间）再走两段队列，
    /// 不在 `known` 里的删掉）；根下嵌着的素材库从 `Dir` 索引里排除，各用库索引。
    /// `version` 是快照的版本：同一会话、同一版本已核对过就不再调 `known`；根在素材库里也不调。
    /// 每个目录会话第一次用到时标脏，由写盘防抖写出索引文件，只留最近用过的 [`DIR_KEEP`] 份。
    /// `recursive == false` 时只取根的直接下级。
    pub fn folder_scope(
        &self,
        generation: u32,
        root: PathBuf,
        recursive: bool,
        version: u64,
        known: KnownFn,
    ) -> ResolvedScope {
        self.ask(
            |reply| Msg::FolderScope {
                generation,
                root,
                recursive,
                version,
                known,
                reply,
            },
            ResolvedScope::default(),
        )
    }

    /// 素材库的查询范围：`None` 为全部素材库（含离线的，查询时计入 `offline`），否则为这些 `uid`。
    pub fn libs_scope(&self, uids: Option<Vec<String>>) -> ResolvedScope {
        self.ask(|r| Msg::LibScope(uids, r), ResolvedScope::default())
    }
}

/// [`Handle::capture`] 收到的、与素材库有关的消息。
#[cfg(test)]
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Sent {
    Mirror(Mirror),
    Libraries(Vec<LibRoot>),
    Hints(Vec<FsHint>),
}

#[cfg(test)]
pub(crate) struct Captured {
    rx: Mutex<Receiver<Msg>>,
    seen: Mutex<Vec<Sent>>,
}

#[cfg(test)]
impl Captured {
    /// 至今收到的全部（按到达顺序，反复调用累加）。
    pub fn sent(&self) -> Vec<Sent> {
        let rx = self.rx.lock().unwrap();
        let mut seen = self.seen.lock().unwrap();
        while let Ok(m) = rx.try_recv() {
            match m {
                Msg::Mirror(m) => seen.push(Sent::Mirror(m)),
                Msg::Libraries(l) => seen.push(Sent::Libraries(l)),
                Msg::Hints(h) => seen.push(Sent::Hints(h)),
                _ => {}
            }
        }
        seen.clone()
    }

    pub fn mirrors(&self) -> Vec<Mirror> {
        self.sent()
            .into_iter()
            .filter_map(|s| match s {
                Sent::Mirror(m) => Some(m),
                Sent::Libraries(_) | Sent::Hints(_) => None,
            })
            .collect()
    }

    pub fn hints(&self) -> Vec<Vec<FsHint>> {
        self.sent()
            .into_iter()
            .filter_map(|s| match s {
                Sent::Hints(h) => Some(h),
                _ => None,
            })
            .collect()
    }

    pub fn libraries(&self) -> Vec<Vec<LibRoot>> {
        self.sent()
            .into_iter()
            .filter_map(|s| match s {
                Sent::Libraries(l) => Some(l),
                Sent::Mirror(_) | Sent::Hints(_) => None,
            })
            .collect()
    }
}

/// 工作线程：取任务前让路给显示通道，执行时兜住 panic（只算这张读不出）。
fn work(runner: &Runner, jobs: &Mutex<Receiver<(u64, Job)>>, tx: &Sender<Msg>) {
    loop {
        build::yield_to_display(runner.gate);
        let next = jobs.lock().unwrap_or_else(|e| e.into_inner()).recv();
        let Ok((epoch, job)) = next else {
            return;
        };
        // 等任务期间显示通道可能忙起来了：动手前再看一次。
        build::yield_to_display(runner.gate);
        let (meta, out) = run_job(runner, job);
        if tx.send(Msg::Done { epoch, meta, out }).is_err() {
            return;
        }
    }
}

fn run_job(runner: &Runner, job: Job) -> (bool, JobOut) {
    match job {
        Job::Meta { root, rel, path } => {
            let out = match catch_unwind(AssertUnwindSafe(|| (runner.meta)(&path))) {
                Ok(Ok(m)) => JobOut::Meta {
                    root,
                    rel,
                    rec: m.rec,
                    prompt: m.prompt,
                    camera: m.camera,
                },
                Ok(Err(Gone)) => JobOut::Gone { root, rel },
                Err(_) => match stamp_of(&path) {
                    Some(s) => {
                        let mut rec = Rec::listed("", s.size, s.mtime_ms);
                        rec.stage = Stage::Unreadable;
                        JobOut::Meta {
                            root,
                            rel,
                            rec,
                            prompt: None,
                            camera: None,
                        }
                    }
                    None => JobOut::Gone { root, rel },
                },
            };
            (true, out)
        }
        Job::Features { root, rel, path } => {
            let f = match catch_unwind(AssertUnwindSafe(|| (runner.features)(&path))) {
                Ok(Ok(f)) => f,
                Ok(Err(Gone)) => return (false, JobOut::Gone { root, rel }),
                Err(_) => match stamp_of(&path) {
                    Some(s) => FeatOut {
                        size: s.size,
                        mtime_ms: s.mtime_ms,
                        colors: Vec::new(),
                        alpha_share: 0,
                        hash: None,
                        stage: Stage::Unreadable,
                    },
                    None => return (false, JobOut::Gone { root, rel }),
                },
            };
            let out = JobOut::Features {
                root,
                rel,
                size: f.size,
                mtime_ms: f.mtime_ms,
                colors: f.colors,
                alpha_share: f.alpha_share,
                hash: f.hash,
                stage: f.stage,
            };
            (false, out)
        }
    }
}

/// `/` 分隔的相对路径接到根上。
pub(super) fn join_rel(root: &Path, rel: &str) -> PathBuf {
    let mut p = root.to_path_buf();
    p.extend(rel.split('/'));
    p
}

/// `p` 相对 `root` 的 `/` 分隔写法；不在里面或名字不是 UTF-8 时为 `None`。
fn rel_of(root: &Path, p: &Path) -> Option<String> {
    let mut parts = Vec::new();
    for c in p.strip_prefix(root).ok()?.components() {
        match c {
            Component::Normal(s) => parts.push(s.to_str()?),
            _ => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// `p` 去掉 `root` 那几级之后的 `/` 分隔写法（按组件数截，Windows 上大小写不同也能用；
/// 先用 `paths::contains` 判断过在里面）；就是 `root` 本身或名字不是 UTF-8 时为 `None`。
fn rel_after(root: &Path, p: &Path) -> Option<String> {
    let mut parts = Vec::new();
    for c in p.components().skip(root.components().count()) {
        match c {
            Component::Normal(s) => parts.push(s.to_str()?),
            _ => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// 相对路径的某一级目录是批量输出目录（不分大小写）。
fn in_output(rel: &str, out_dir: &str) -> bool {
    if out_dir.is_empty() {
        return false;
    }
    let out = out_dir.to_lowercase();
    let mut dirs: Vec<&str> = rel.split('/').collect();
    dirs.pop();
    dirs.iter().any(|d| d.to_lowercase() == out)
}

type ListFn = fn(&Path, &str) -> Option<Vec<(String, u64, i64)>>;

/// 整棵列一遍根目录（跳过规则同目录会话，另跳过批量输出目录）；根目录不在时为 `None`。
fn list(root: &Path, out_dir: &str) -> Option<Vec<(String, u64, i64)>> {
    if !root.is_dir() {
        return None;
    }
    let mut out = Vec::new();
    scan::scan(root, true, &AtomicBool::new(false), &mut |batch| {
        for e in batch {
            if let Some(rel) = rel_of(root, &e.path)
                && !in_output(&rel, out_dir)
            {
                out.push((rel, e.size, e.mtime_ms));
            }
        }
    });
    Some(out)
}

/// 把各自已排好的几列合成一列：每次取各列队首里最靠前的，列内次序不变；`limit` 截断。
fn merge_ranked<T>(
    lists: Vec<Vec<T>>,
    cmp: impl Fn(&T, &T) -> Ordering,
    limit: Option<usize>,
) -> Vec<T> {
    let total: usize = lists.iter().map(Vec::len).sum();
    let cap = limit.map_or(total, |l| l.min(total));
    let mut lists: Vec<VecDeque<T>> = lists.into_iter().map(VecDeque::from).collect();
    let mut out = Vec::with_capacity(cap);
    while out.len() < cap {
        let mut best: Option<usize> = None;
        for i in 0..lists.len() {
            let Some(x) = lists[i].front() else {
                continue;
            };
            if best.is_none_or(|b| {
                lists[b]
                    .front()
                    .is_some_and(|y| cmp(x, y) == Ordering::Less)
            }) {
                best = Some(i);
            }
        }
        let Some(b) = best else {
            break;
        };
        out.extend(lists[b].pop_front());
    }
    out
}

/// 一个根：索引与它的两段队列。
struct Root {
    ix: Index,
    online: bool,
    meta_q: VecDeque<String>,
    feat_q: VecDeque<String>,
    /// 在队列里的（队列里另有已作废的项，取出时按它判断）。
    queued: HashSet<String>,
    /// 已派给工作线程、结果未回的。
    inflight: HashSet<String>,
    /// 最近一次列目录的序号。
    scan_seq: u64,
    /// 有一次列目录还没回；期间再要核对只记一笔，回来后补一次。
    scanning: bool,
    rescan_again: bool,
    /// 监听器（启动中或已启动）；离线、移除或换根时随 `Root` 一起丢弃。
    watch: Option<LibWatch>,
    /// 当前这次监听启动的编号。
    watch_gen: u64,
    /// 监听没启动成或运行中报错：不能自动更新。
    watch_failed: bool,
    /// 监听失败的库下一次整棵核对的时刻。
    rescan_at: Option<Instant>,
}

impl Root {
    fn new(ix: Index, online: bool) -> Root {
        Root {
            ix,
            online,
            meta_q: VecDeque::new(),
            feat_q: VecDeque::new(),
            queued: HashSet::new(),
            inflight: HashSet::new(),
            scan_seq: 0,
            scanning: false,
            rescan_again: false,
            watch: None,
            watch_gen: 0,
            watch_failed: false,
            rescan_at: None,
        }
    }

    fn rec(&self, rel: &str) -> Option<&Rec> {
        self.ix.by_rel.get(rel).map(|&i| &self.ix.recs[i as usize])
    }

    /// 按记录的阶段排进对应的队列；已在队列里或在途的不重复排。
    fn enqueue(&mut self, rel: &str) {
        if !self.online || self.queued.contains(rel) || self.inflight.contains(rel) {
            return;
        }
        let q = match self.rec(rel).map(|r| r.stage) {
            Some(Stage::Listed) => &mut self.meta_q,
            Some(Stage::Meta) => &mut self.feat_q,
            _ => return,
        };
        q.push_back(rel.to_string());
        self.queued.insert(rel.to_string());
    }

    fn clear_queues(&mut self) {
        self.meta_q.clear();
        self.feat_q.clear();
        self.queued.clear();
    }

    /// 取下一个任务（元数据段或特征段）。
    fn pop(&mut self, slot: usize, meta: bool) -> Option<Job> {
        if !self.online {
            return None;
        }
        let want = if meta { Stage::Listed } else { Stage::Meta };
        loop {
            let rel = if meta {
                self.meta_q.pop_front()?
            } else {
                self.feat_q.pop_front()?
            };
            if !self.queued.remove(&rel) || self.inflight.contains(&rel) {
                continue;
            }
            if self.rec(&rel).map(|r| r.stage) != Some(want) {
                // 排队期间阶段变了：按现在的阶段重排。
                self.enqueue(&rel);
                continue;
            }
            self.inflight.insert(rel.clone());
            let path = join_rel(&self.ix.root, &rel);
            return Some(if meta {
                Job::Meta {
                    root: slot,
                    rel,
                    path,
                }
            } else {
                Job::Features {
                    root: slot,
                    rel,
                    path,
                }
            });
        }
    }

    /// 还没建完（只有路径或只有元数据）的张数；离线的根不算。
    fn outstanding(&self) -> u32 {
        if !self.online {
            return 0;
        }
        self.ix
            .recs
            .iter()
            .filter(|r| matches!(r.stage, Stage::Listed | Stage::Meta))
            .count() as u32
    }
}

/// 相机名换成字典序号（加一）；字典满了记 0。
fn camera_id(ix: &mut Index, name: String) -> u16 {
    if let Some(i) = ix.cameras.iter().position(|c| *c == name) {
        return i as u16 + 1;
    }
    if ix.cameras.len() >= usize::from(u16::MAX) {
        return 0;
    }
    ix.cameras.push(name);
    ix.cameras.len() as u16
}

/// 处理一批提示时攒下的后续动作。
#[derive(Default)]
struct HintCx {
    /// 要整棵核对的根。
    rescan: BTreeSet<usize>,
    /// （根，相对路径）：这个目录没了，它下面的记录都删。
    dir_gone: Vec<(usize, String)>,
    changed: BTreeSet<usize>,
}

/// 索引线程的状态。
struct Indexer {
    dir: PathBuf,
    registry: Arc<Registry>,
    emit: Emit,
    /// 交给列目录线程回信用。
    tx: Sender<Msg>,
    jobs: Sender<(u64, Job)>,
    workers: usize,
    save_delay: Duration,
    watch_mode: WatchMode,
    unwatched_rescan: Duration,
    /// 监听启动的编号发生器（各根共用，只增不减）。
    watch_seq: u64,
    /// 列目录的函数（测试可换成会 panic 的）。
    lister: ListFn,
    /// 上一次报出去的“无法自动更新”的库数。
    last_unwatched: u32,
    /// 根的序号就是下标，拿掉的根留空位，序号不复用。
    roots: Vec<Option<Root>>,
    /// 库还没进清单时先到的镜像（按 uid）：清单到了再应用，清单里没有的丢掉。
    pending: HashMap<String, Vec<Mirror>>,
    focus: Vec<PathBuf>,
    out_dir: String,
    /// 每次重建加一，之前派出的任务与列目录的结果作废。
    epoch: u64,
    inflight: usize,
    meta_inflight: usize,
    /// 这一轮建完的张数（发出 `done == total` 后清零）。
    done: u32,
    last_progress: Option<(u32, u32)>,
    progress_at: Option<Instant>,
    progress_due: bool,
    save_at: Option<Instant>,
    changed: BTreeSet<u32>,
    changed_at: Option<Instant>,
    /// 上一次写盘记“最近用过”的（目录会话代号，懒建索引的根）。
    dir_used: Option<(u32, PathBuf)>,
    /// 懒建索引最近一次按哪份快照核对过：（会话代号，根，快照版本）。
    reconciled: Option<(u32, PathBuf, u64)>,
    /// 素材库里记录的改名：（序号，库 `uid`，旧相对路径，新相对路径），供搜索会话保住 `FileId`。
    renames: VecDeque<(u64, String, String, String)>,
    rename_seq: u64,
    /// 智能文件夹与它们的计数：清单、时区偏移、防抖时长、到点时刻、上一次发出去的计数、库编号与 `uid` 的对应。
    smart: Vec<SavedFolder>,
    /// 最近一次发给前端的清单（库编号按当次换好）：库清单变了、换出来不一样才重发。
    smart_wire: Option<Vec<SmartFolder>>,
    smart_tz: i32,
    smart_delay: Duration,
    smart_at: Option<Instant>,
    smart_sent: Option<Vec<SmartCount>>,
    /// 最近一次算出的计数（`smart_counts` 命令读它；不受重发标记影响）。
    smart_last: Vec<SmartCount>,
    /// 库 `uid` → 当次的库编号（`LibraryId.0`）：发给前端的智能文件夹按它换回编号。
    lib_ids: HashMap<String, u32>,
}

impl Indexer {
    fn new(
        dir: PathBuf,
        registry: Arc<Registry>,
        emit: Emit,
        tx: Sender<Msg>,
        jobs: Sender<(u64, Job)>,
        workers: usize,
        opts: Opts,
    ) -> Indexer {
        Indexer {
            dir,
            registry,
            emit,
            tx,
            jobs,
            workers,
            save_delay: opts.save_delay,
            watch_mode: opts.watch,
            unwatched_rescan: opts.unwatched_rescan,
            watch_seq: 0,
            lister: opts.lister,
            roots: Vec::new(),
            last_unwatched: 0,
            pending: HashMap::new(),
            focus: Vec::new(),
            out_dir: DEFAULT_BATCH_DIR.to_string(),
            epoch: 0,
            inflight: 0,
            meta_inflight: 0,
            done: 0,
            last_progress: None,
            progress_at: None,
            progress_due: false,
            save_at: None,
            changed: BTreeSet::new(),
            changed_at: None,
            dir_used: None,
            reconciled: None,
            renames: VecDeque::new(),
            rename_seq: 0,
            smart: Vec::new(),
            smart_wire: None,
            smart_tz: 0,
            smart_delay: smart::COUNT_DELAY,
            smart_at: None,
            smart_sent: None,
            smart_last: Vec::new(),
            lib_ids: HashMap::new(),
        }
    }

    fn run(mut self, rx: Receiver<Msg>) {
        let ack = loop {
            let wait = self
                .next_deadline()
                .map_or(IDLE_WAIT, |d| d.saturating_duration_since(Instant::now()));
            let msg = match rx.recv_timeout(wait) {
                Ok(Msg::Quit(ack)) => break Some(ack),
                Err(RecvTimeoutError::Disconnected) => break None,
                Ok(msg) => Some(msg),
                Err(RecvTimeoutError::Timeout) => None,
            };
            // 一条消息出错不拖垮线程：尽力写盘后接着收。
            let step = catch_unwind(AssertUnwindSafe(|| {
                if let Some(msg) = msg {
                    self.handle(msg);
                }
                self.report_unwatched();
                self.dispatch();
                self.tick(Instant::now());
            }));
            if step.is_err() {
                let _ = catch_unwind(AssertUnwindSafe(|| self.save_all()));
            }
        };
        let _ = catch_unwind(AssertUnwindSafe(|| self.save_all()));
        if let Some(ack) = ack {
            let _ = ack.send(());
        }
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Libraries(libs) => self.on_libraries(libs),
            Msg::Mirror(m) => self.on_mirror(m),
            Msg::Focus(f) => self.focus = f,
            Msg::OutputDir(n) => self.out_dir = n,
            Msg::Flush(r) => {
                self.save_all();
                let _ = r.send(());
            }
            Msg::Rebuild => self.on_rebuild(),
            Msg::SmartFolders(items) => {
                self.smart = items;
                // 清单变了：下一次求值一定重发，晚挂上的前端也能补到。
                self.smart_sent = None;
                self.smart_wire = None;
                self.emit_smart_folders();
                // 清单变了：新文件夹的计数不必等防抖。
                self.smart_at = Some(Instant::now());
            }
            Msg::SmartCountsGet(r) => {
                let _ = r.send(self.smart_last.clone());
            }
            Msg::SmartTz(tz) => {
                if self.smart_tz != tz {
                    self.smart_tz = tz;
                    self.smart_sent = None;
                    self.schedule_smart();
                }
            }
            #[cfg(test)]
            Msg::SmartDelay(d) => self.smart_delay = d,
            Msg::Hints(h) => self.on_hints(h),
            Msg::WatchStarted { slot, wgen, ok } => self.on_watch_started(slot, wgen, ok),
            Msg::WatchLost { slot, wgen } => self.on_watch_lost(slot, wgen),
            Msg::Query(req, r) => {
                let _ = r.send(self.query(*req));
            }
            Msg::Session(req, r) => {
                let _ = r.send(self.session_query(*req));
            }
            Msg::Status(r) => {
                let _ = r.send(self.status());
            }
            Msg::RecOf(path, r) => {
                let _ = r.send(self.rec_of(&path));
            }
            Msg::Facets(scope, r) => {
                let _ = r.send(self.facets(&scope));
            }
            Msg::DupSnapshot(uid, r) => {
                let snap = self
                    .lib_slot(&uid)
                    .and_then(|s| self.root(s))
                    .filter(|r| r.online)
                    .map(|r| DupSnapshot {
                        root: r.ix.root.clone(),
                        recs: r.ix.recs.clone(),
                        cursor: self.rename_seq,
                    });
                let _ = r.send(snap);
            }
            Msg::SetBlakes(uid, items) => self.on_set_blakes(&uid, items),
            Msg::LibScope(uids, r) => {
                let _ = r.send(self.lib_scope(uids));
            }
            Msg::FolderScope {
                generation,
                root,
                recursive,
                version,
                known,
                reply,
            } => {
                let scope = self.folder_scope(generation, root, recursive, version, known);
                let _ = reply.send(scope);
            }
            Msg::Listed {
                slot,
                epoch,
                seq,
                entries,
            } => self.on_listed(slot, epoch, seq, entries),
            Msg::Done { epoch, meta, out } => self.on_done(epoch, meta, out),
            Msg::Quit(_) => {}
            #[cfg(test)]
            Msg::Panic => panic!("测试里故意的 panic"),
            #[cfg(test)]
            Msg::Dump(uid, r) => {
                let recs = self
                    .lib_slot(&uid)
                    .and_then(|s| self.root(s))
                    .map(|r| r.ix.recs.clone())
                    .unwrap_or_default();
                let _ = r.send(recs);
            }
        }
    }

    fn root(&self, slot: usize) -> Option<&Root> {
        self.roots.get(slot).and_then(Option::as_ref)
    }

    fn root_mut(&mut self, slot: usize) -> Option<&mut Root> {
        self.roots.get_mut(slot).and_then(Option::as_mut)
    }

    fn schedule_smart(&mut self) {
        if !self.smart.is_empty() {
            let at = Instant::now() + self.smart_delay;
            self.smart_at.get_or_insert(at);
        }
    }

    /// 对每个智能文件夹求值一次；与上次发出去的相同就不再发。
    fn send_smart_counts(&mut self) {
        let clock = Clock {
            now_ms: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as i64),
            tz_offset_min: self.smart_tz,
        };
        let counts: Vec<SmartCount> = self
            .smart
            .iter()
            .map(|f| {
                let scope = smart::resolve_saved(&f.scope, |u| self.lib_scope(u));
                let req = QueryReq {
                    query: f.query.clone(),
                    clock,
                    scope,
                    similar: None,
                };
                let count = self.ranked(req, &mut QueryResp::default()).len() as u32;
                SmartCount { id: f.id, count }
            })
            .collect();
        self.smart_last.clone_from(&counts);
        if self.smart_sent.as_ref() != Some(&counts) {
            self.smart_sent = Some(counts.clone());
            (self.emit)(SearchEvent::SmartCounts { items: counts });
        }
    }

    /// 把智能文件夹清单按当次的库编号换好发给前端；与上次发的一样就不发。
    fn emit_smart_folders(&mut self) {
        let items: Vec<SmartFolder> = self
            .smart
            .iter()
            .map(|f| f.to_wire(&self.lib_ids))
            .collect();
        if self.smart_wire.as_ref() != Some(&items) {
            self.smart_wire = Some(items.clone());
            (self.emit)(SearchEvent::SmartFolders { items });
        }
    }

    fn mark_changed(&mut self, slot: usize) {
        self.schedule_smart();
        self.changed.insert(slot as u32);
        self.changed_at
            .get_or_insert_with(|| Instant::now() + CHANGED_DELAY);
    }

    fn on_set_blakes(&mut self, uid: &str, items: Vec<(String, u64, i64, [u8; 16])>) {
        let Some(slot) = self.lib_slot(uid) else {
            return;
        };
        let Some(r) = self.roots.get_mut(slot).and_then(Option::as_mut) else {
            return;
        };
        // 写了的记录标脏，由写盘防抖（`tick`）写出。
        for (rel, size, mtime_ms, blake) in items {
            r.ix.set_blake(&rel, size, mtime_ms, blake);
        }
    }

    fn lib_slot(&self, uid: &str) -> Option<usize> {
        self.roots.iter().position(|r| {
            r.as_ref()
                .is_some_and(|r| matches!(&r.ix.kind, RootKind::Lib { uid: u } if u == uid))
        })
    }

    fn on_libraries(&mut self, libs: Vec<LibRoot>) {
        self.lib_ids = libs.iter().map(|l| (l.uid.clone(), l.id)).collect();
        // 库编号可能变了（移除后撤销会拿到新编号）：智能文件夹按 uid 重新换算后重发。
        if !self.smart.is_empty() {
            self.emit_smart_folders();
        }
        // 库变了：嵌套库的排除范围可能跟着变，下一次查询重新核对；落进库里的懒建索引放掉。
        self.reconciled = None;
        let lib_roots: Vec<PathBuf> = libs.iter().map(|l| l.root.clone()).collect();
        self.drop_dirs_inside(&lib_roots);
        self.pending
            .retain(|uid, _| libs.iter().any(|l| &l.uid == uid));
        for slot in 0..self.roots.len() {
            let gone = self.root(slot).is_some_and(|r| match &r.ix.kind {
                RootKind::Lib { uid } => !libs.iter().any(|l| &l.uid == uid),
                RootKind::Dir => false,
            });
            if gone {
                // 索引文件留着：删文件是素材库移除时另发的事。
                self.roots[slot] = None;
                self.mark_changed(slot);
                self.progress_due = true;
            }
        }
        for lib in libs {
            match self.lib_slot(&lib.uid) {
                Some(slot) if self.root(slot).is_some_and(|r| r.ix.root == lib.root) => {
                    let Some(r) = self.root_mut(slot) else {
                        continue;
                    };
                    let was = std::mem::replace(&mut r.online, lib.online);
                    if was == lib.online {
                        continue;
                    }
                    if !lib.online {
                        r.clear_queues();
                        // 离线的库不监听、不计入“无法自动更新”。
                        r.watch = None;
                        r.watch_failed = false;
                        r.rescan_at = None;
                    }
                    self.mark_changed(slot);
                    // 离线的根不再计入进度：别让界面停在旧的 done < total。
                    self.progress_due = true;
                    if lib.online {
                        self.scan(slot);
                        self.start_watch(slot);
                    }
                }
                found => {
                    if let Some(slot) = found {
                        self.roots[slot] = None;
                        self.progress_due = true;
                    }
                    let kind = RootKind::Lib { uid: lib.uid };
                    let ix = store::load(&self.dir, &kind, &lib.root)
                        .unwrap_or_else(|| Index::new(lib.root.clone(), kind));
                    let uid = match &ix.kind {
                        RootKind::Lib { uid } => uid.clone(),
                        RootKind::Dir => String::new(),
                    };
                    self.roots.push(Some(Root::new(ix, lib.online)));
                    let slot = self.roots.len() - 1;
                    self.mark_changed(slot);
                    for m in self.pending.remove(&uid).unwrap_or_default() {
                        self.on_mirror(m);
                    }
                    if lib.online {
                        self.scan(slot);
                        self.start_watch(slot);
                    }
                }
            }
        }
    }

    /// 给在线的根起监听器；结果以 `WatchStarted` 回来。
    fn start_watch(&mut self, slot: usize) {
        if self.watch_mode == WatchMode::Off {
            return;
        }
        self.watch_seq += 1;
        let wgen = self.watch_seq;
        let Some(r) = self.root_mut(slot) else { return };
        r.watch_gen = wgen;
        r.watch_failed = false;
        r.rescan_at = None;
        let root = r.ix.root.clone();
        let (t1, t2, t3) = (self.tx.clone(), self.tx.clone(), self.tx.clone());
        let sinks = Sinks {
            started: Box::new(move |ok| {
                let _ = t1.send(Msg::WatchStarted { slot, wgen, ok });
            }),
            hints: Box::new(move |h| {
                let _ = t2.send(Msg::Hints(h));
            }),
            lost: Box::new(move || {
                let _ = t3.send(Msg::WatchLost { slot, wgen });
            }),
        };
        let w = watch::spawn(root, self.watch_mode, sinks);
        if let Some(r) = self.root_mut(slot) {
            r.watch = w;
        }
    }

    fn on_watch_started(&mut self, slot: usize, wgen: u64, ok: bool) {
        if !self
            .root(slot)
            .is_some_and(|r| r.online && r.watch_gen == wgen)
        {
            return;
        }
        if ok {
            // 监听好之前的变化它没看见：整棵核对一次补上空档（没变的记录不会重读）。
            self.request_scan(slot);
        } else {
            self.watch_failed(slot);
        }
    }

    fn on_watch_lost(&mut self, slot: usize, wgen: u64) {
        if !self
            .root(slot)
            .is_some_and(|r| r.online && r.watch_gen == wgen)
        {
            return;
        }
        self.watch_failed(slot);
        // 出错期间可能丢了事件。
        self.request_scan(slot);
    }

    /// 记监听失败：此后每 `unwatched_rescan` 整棵核对一次。
    fn watch_failed(&mut self, slot: usize) {
        let next = Instant::now() + self.unwatched_rescan;
        let Some(r) = self.root_mut(slot) else { return };
        r.watch = None;
        r.watch_failed = true;
        r.rescan_at = Some(next);
    }

    /// 包含 `p` 的在线根的序号。素材库互不嵌套，但懒建的 `Dir` 索引下可能嵌着库：取最深的那个。
    ///
    /// 有素材库包含 `p` 就一定是它（库互不嵌套）：库自己的监听提示不会被懒建索引截走。
    fn slot_of(&self, p: &Path) -> Option<usize> {
        self.roots
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                let r = r.as_ref().filter(|r| r.online)?;
                let lib = matches!(r.ix.kind, RootKind::Lib { .. });
                p.starts_with(&r.ix.root)
                    .then(|| (lib, r.ix.root.components().count(), i))
            })
            .max()
            .map(|x| x.2)
    }

    /// 这个文件该不该进索引：图片扩展名、不在跳过的目录里、不在批量输出目录里。
    fn eligible(&self, slot: usize, p: &Path, rel: &str) -> bool {
        let Some(r) = self.root(slot) else {
            return false;
        };
        scan::is_image_path(p)
            && !scan::is_skipped_path(&r.ix.root, p)
            && !in_output(rel, &self.out_dir)
    }

    fn eligible_dir(&self, slot: usize, p: &Path, rel: &str) -> bool {
        let Some(r) = self.root(slot) else {
            return false;
        };
        !scan::is_skipped_path(&r.ix.root, p) && !in_output(&format!("{rel}/x"), &self.out_dir)
    }

    fn on_hints(&mut self, hints: Vec<FsHint>) {
        let mut cx = HintCx::default();
        for h in hints {
            match h {
                FsHint::Touched(p) => self.hint_touched(&p, &mut cx),
                FsHint::Renamed { from, to } => self.hint_renamed(&from, &to, &mut cx),
                FsHint::Listed(d) => self.hint_listed(&d, &mut cx),
            }
        }
        // 消失的目录：它下面的记录一并删（每个根一遍）。
        let mut by_slot: HashMap<usize, HashSet<String>> = HashMap::new();
        for (slot, rel) in std::mem::take(&mut cx.dir_gone) {
            by_slot.entry(slot).or_default().insert(rel);
        }
        for (slot, dirs) in by_slot {
            let Some(r) = self.root_mut(slot) else {
                continue;
            };
            let doomed: Vec<String> =
                r.ix.recs
                    .iter()
                    .filter(|x| {
                        let mut up = x.rel.as_str();
                        while let Some((parent, _)) = up.rsplit_once('/') {
                            if dirs.contains(parent) {
                                return true;
                            }
                            up = parent;
                        }
                        false
                    })
                    .map(|x| x.rel.clone())
                    .collect();
            for rel in &doomed {
                r.ix.remove(rel);
                r.queued.remove(rel);
            }
            if !doomed.is_empty() {
                cx.changed.insert(slot);
            }
        }
        for slot in std::mem::take(&mut cx.rescan) {
            self.request_scan(slot);
        }
        if !cx.changed.is_empty() {
            self.progress_due = true;
        }
        for slot in cx.changed {
            self.mark_changed(slot);
        }
    }

    fn hint_touched(&mut self, p: &Path, cx: &mut HintCx) {
        let Some(slot) = self.slot_of(p) else { return };
        let Some(root) = self.root(slot).map(|r| r.ix.root.clone()) else {
            return;
        };
        if p == root {
            cx.rescan.insert(slot);
            return;
        }
        let Some(rel) = rel_of(&root, p) else { return };
        if p.is_dir() {
            if self.eligible_dir(slot, p, &rel) {
                cx.rescan.insert(slot);
            }
            return;
        }
        match stamp_of(p) {
            Some(st) => self.touch_file(slot, p, &rel, st, cx),
            None => self.vanished(slot, p, &rel, cx),
        }
    }

    /// 文件存在：新的或大小、修改时间变了的重置为待读元数据，没变的不动。
    fn touch_file(&mut self, slot: usize, p: &Path, rel: &str, st: scan::Stamp, cx: &mut HintCx) {
        let eligible = self.eligible(slot, p, rel);
        let Some(r) = self.root_mut(slot) else { return };
        if !eligible {
            // 改成了别的扩展名、挪进了跳过的目录：不再属于索引。
            if r.rec(rel).is_some() {
                r.ix.remove(rel);
                r.queued.remove(rel);
                cx.changed.insert(slot);
            }
            return;
        }
        let same = r
            .rec(rel)
            .is_some_and(|x| x.size == st.size && x.mtime_ms == st.mtime_ms);
        if !same {
            r.ix.upsert(Rec::listed(rel, st.size, st.mtime_ms));
            cx.changed.insert(slot);
        }
        r.enqueue(rel);
    }

    /// 路径不存在了：有记录就是文件，删；没有记录又不像图片文件，可能是整个目录没了。
    fn vanished(&mut self, slot: usize, p: &Path, rel: &str, cx: &mut HintCx) {
        let Some(r) = self.root_mut(slot) else { return };
        if r.rec(rel).is_some() {
            r.ix.remove(rel);
            r.queued.remove(rel);
            cx.changed.insert(slot);
        } else if !scan::is_image_path(p) {
            cx.dir_gone.push((slot, rel.to_string()));
        }
    }

    fn hint_renamed(&mut self, from: &Path, to: &Path, cx: &mut HintCx) {
        let (sf, st) = (self.slot_of(from), self.slot_of(to));
        let root_of = |s: Option<usize>| s.and_then(|s| self.root(s)).map(|r| r.ix.root.clone());
        let (rf, rt) = (root_of(sf), root_of(st));
        if rf.as_deref() == Some(from) || rt.as_deref() == Some(to) {
            cx.rescan.extend(sf);
            cx.rescan.extend(st);
            return;
        }
        let (Some(a), Some(b), Some(rf), Some(rt)) = (sf, st, rf.clone(), rt) else {
            // 一头在库外：库里的那头按消失 / 新增处理。
            if let (Some(slot), Some(root)) = (sf, rf)
                && let Some(rel) = rel_of(&root, from)
            {
                self.vanished(slot, from, &rel, cx);
            }
            if st.is_some() {
                self.hint_touched(to, cx);
            }
            return;
        };
        let (Some(rel_f), Some(rel_t)) = (rel_of(&rf, from), rel_of(&rt, to)) else {
            return;
        };
        if a != b {
            self.vanished(a, from, &rel_f, cx);
            self.hint_touched(to, cx);
            return;
        }
        if to.is_dir() {
            if self.eligible_dir(a, to, &rel_t) {
                self.rename_prefix(a, &rel_f, &rel_t, cx);
            } else {
                cx.dir_gone.push((a, rel_f));
            }
            return;
        }
        let known = self.root(a).is_some_and(|r| r.rec(&rel_f).is_some());
        if !known {
            self.hint_touched(to, cx);
            return;
        }
        if self.eligible(a, to, &rel_t) {
            if let Some(r) = self.root_mut(a) {
                r.ix.rename(&rel_f, &rel_t);
                r.queued.remove(&rel_f);
            }
            self.log_rename(a, &rel_f, &rel_t);
            cx.changed.insert(a);
            // 改名不改内容：沿用特征；只有大小或修改时间对不上时才重读。
            self.hint_touched(to, cx);
        } else if let Some(r) = self.root_mut(a) {
            r.ix.remove(&rel_f);
            r.queued.remove(&rel_f);
            cx.changed.insert(a);
        }
    }

    /// 目录改名：它下面的记录换前缀，特征跟着走。
    fn rename_prefix(&mut self, slot: usize, from: &str, to: &str, cx: &mut HintCx) {
        let Some(r) = self.root_mut(slot) else { return };
        let head = format!("{from}/");
        let moves: Vec<(String, String)> =
            r.ix.recs
                .iter()
                .filter_map(|x| {
                    x.rel
                        .strip_prefix(&head)
                        .map(|rest| (x.rel.clone(), format!("{to}/{rest}")))
                })
                .collect();
        for (old, new) in &moves {
            r.ix.rename(old, new);
            r.queued.remove(old);
            r.enqueue(new);
        }
        for (old, new) in &moves {
            self.log_rename(slot, old, new);
        }
        if !moves.is_empty() {
            cx.changed.insert(slot);
        }
    }

    /// 目录的直接下级里已不存在的记录删掉（只删不增，新文件由各自的 `Touched` 管）。
    fn hint_listed(&mut self, dir: &Path, cx: &mut HintCx) {
        let Some(slot) = self.slot_of(dir) else {
            return;
        };
        let Some(r) = self.root_mut(slot) else { return };
        let rel_dir = rel_of(&r.ix.root, dir).unwrap_or_default();
        let gone: Vec<String> =
            r.ix.recs
                .iter()
                .filter(|x| {
                    let parent = x.rel.rsplit_once('/').map_or("", |(d, _)| d);
                    parent == rel_dir && !join_rel(&r.ix.root, &x.rel).exists()
                })
                .map(|x| x.rel.clone())
                .collect();
        for rel in &gone {
            r.ix.remove(rel);
            r.queued.remove(rel);
        }
        if !gone.is_empty() {
            cx.changed.insert(slot);
        }
    }

    /// 标注镜像：只经 `Index::set_annot` / `clear_annot` 写，检索文本才跟着变。
    fn on_mirror(&mut self, m: Mirror) {
        match m {
            Mirror::Lib { ref uid, .. } | Mirror::Delta { ref uid, .. } => {
                let Some(slot) = self.lib_slot(uid) else {
                    let uid = uid.clone();
                    // 全量盖过之前攒下的一切；增量接在后面。
                    let q = self.pending.entry(uid).or_default();
                    if matches!(m, Mirror::Lib { .. }) {
                        q.clear();
                    }
                    q.push(m);
                    return;
                };
                match m {
                    Mirror::Lib { items, .. } => self.apply_lib(slot, items),
                    Mirror::Delta {
                        upserts, removes, ..
                    } => self.apply_delta(slot, upserts, removes),
                    Mirror::LibGone { .. } => {}
                }
            }
            Mirror::LibGone { uid } => {
                self.pending.remove(&uid);
                if let Some(slot) = self.lib_slot(&uid) {
                    self.roots[slot] = None;
                    self.mark_changed(slot);
                    self.progress_due = true;
                }
                store::remove(&self.dir, &RootKind::Lib { uid }, Path::new(""));
            }
        }
    }

    /// 全量替换：不在里面的旧项清掉，其余按需写入。
    fn apply_lib(&mut self, slot: usize, items: Vec<(String, AnnotLite)>) {
        let Some(r) = self.root_mut(slot) else { return };
        let keep: HashSet<&str> = items.iter().map(|(k, _)| k.as_str()).collect();
        let stale: Vec<String> =
            r.ix.annots
                .keys()
                .filter(|k| !keep.contains(k.as_str()))
                .cloned()
                .collect();
        let mut changed = !stale.is_empty();
        for k in stale {
            r.ix.clear_annot(&k);
        }
        for (k, a) in items {
            if r.ix.annots.get(&k) != Some(&a) {
                r.ix.set_annot(&k, a);
                changed = true;
            }
        }
        if changed {
            self.mark_changed(slot);
        }
    }

    fn apply_delta(
        &mut self,
        slot: usize,
        upserts: Vec<(String, AnnotLite)>,
        removes: Vec<String>,
    ) {
        let Some(r) = self.root_mut(slot) else { return };
        let mut changed = false;
        for k in removes {
            if r.ix.annots.contains_key(&k) {
                r.ix.clear_annot(&k);
                changed = true;
            }
        }
        for (k, a) in upserts {
            if r.ix.annots.get(&k) != Some(&a) {
                r.ix.set_annot(&k, a);
                changed = true;
            }
        }
        if changed {
            self.mark_changed(slot);
        }
    }

    /// 在后台线程里整棵列一遍，结果以 `Listed` 交回。
    fn scan(&mut self, slot: usize) {
        // 懒建索引不自己列目录：它按目录会话的条目核对（见 `folder_scope`）。
        let Some(r) = self
            .root_mut(slot)
            .filter(|r| matches!(r.ix.kind, RootKind::Lib { .. }))
        else {
            return;
        };
        r.scan_seq += 1;
        r.rescan_again = false;
        let (root, seq) = (r.ix.root.clone(), r.scan_seq);
        let (tx, epoch, out_dir) = (self.tx.clone(), self.epoch, self.out_dir.clone());
        let self_list = self.lister;
        // 起不来就当这次没列：索引保持原样。
        let ok = std::thread::Builder::new()
            .name("glance-index-scan".into())
            .spawn(move || {
                // panic 也要交回结果（读不出按根目录不在算），否则 `scanning` 永远为真。
                let entries =
                    catch_unwind(AssertUnwindSafe(|| (self_list)(&root, &out_dir))).unwrap_or(None);
                let _ = tx.send(Msg::Listed {
                    slot,
                    epoch,
                    seq,
                    entries,
                });
            })
            .is_ok();
        if let Some(r) = self.root_mut(slot) {
            r.scanning = ok;
        }
    }

    /// 要求整棵核对一次：已有一次在途就只记一笔，它回来后补一次（连续的事件不会让核对永远赶不上）。
    fn request_scan(&mut self, slot: usize) {
        let Some(r) = self.root_mut(slot).filter(|r| r.online) else {
            return;
        };
        if r.scanning {
            r.rescan_again = true;
        } else {
            self.scan(slot);
        }
    }

    /// 与索引比对：新文件与大小或修改时间变了的重置为 `Listed`，消失的删掉，未建完的入队。
    fn on_listed(
        &mut self,
        slot: usize,
        epoch: u64,
        seq: u64,
        entries: Option<Vec<(String, u64, i64)>>,
    ) {
        if epoch != self.epoch {
            return;
        }
        let Some(r) = self.root_mut(slot).filter(|r| r.scan_seq == seq) else {
            return;
        };
        r.scanning = false;
        let again = std::mem::take(&mut r.rescan_again);
        let Some(entries) = entries.filter(|_| r.online) else {
            return;
        };
        let mut seen = HashSet::with_capacity(entries.len());
        let mut touched = false;
        for (rel, size, mtime_ms) in entries {
            let same = r
                .rec(&rel)
                .is_some_and(|x| x.size == size && x.mtime_ms == mtime_ms);
            if !same {
                r.ix.upsert(Rec::listed(&rel, size, mtime_ms));
                touched = true;
            }
            r.enqueue(&rel);
            seen.insert(rel);
        }
        let gone: Vec<String> =
            r.ix.recs
                .iter()
                .filter(|x| !seen.contains(&x.rel))
                .map(|x| x.rel.clone())
                .collect();
        for rel in &gone {
            r.ix.remove(rel);
            r.queued.remove(rel);
        }
        if touched || !gone.is_empty() {
            self.mark_changed(slot);
        }
        self.progress_due = true;
        if again {
            self.request_scan(slot);
        }
    }

    fn on_done(&mut self, epoch: u64, meta: bool, out: JobOut) {
        self.inflight = self.inflight.saturating_sub(1);
        if meta {
            self.meta_inflight = self.meta_inflight.saturating_sub(1);
        }
        if epoch != self.epoch {
            return;
        }
        self.progress_due = true;
        let (slot, rel) = match &out {
            JobOut::Meta { root, rel, .. }
            | JobOut::Features { root, rel, .. }
            | JobOut::Gone { root, rel } => (*root, rel.clone()),
        };
        let Some(r) = self.root_mut(slot) else {
            return;
        };
        r.inflight.remove(&rel);
        let mut finished = false;
        let mut changed = false;
        match out {
            JobOut::Meta {
                mut rec,
                prompt,
                camera,
                ..
            } => {
                // 记录还在等元数据就收下，状态以结果里的为准：`run_meta` 读前读后比过，
                // 那是它读到的那一份（列目录之后文件又变了也不再白读一遍）。
                if r.rec(&rel).is_some_and(|x| x.stage == Stage::Listed) {
                    rec.rel = rel.clone();
                    rec.camera = camera.map_or(0, |c| camera_id(&mut r.ix, c));
                    finished = rec.stage == Stage::Unreadable;
                    r.ix.upsert(rec);
                    r.ix.set_prompt(&rel, prompt);
                    changed = true;
                }
            }
            JobOut::Features {
                size,
                mtime_ms,
                colors,
                alpha_share,
                hash,
                stage,
                ..
            } => {
                let cur = r.rec(&rel).filter(|x| x.stage == Stage::Meta);
                if cur.is_some_and(|x| x.size != size || x.mtime_ms != mtime_ms) {
                    // 读元数据之后文件变了：按特征任务读到的那份状态退回 Listed，重读元数据。
                    r.ix.upsert(Rec::listed(&rel, size, mtime_ms));
                    changed = true;
                } else if let Some(x) = cur {
                    let mut rec = x.clone();
                    rec.colors = colors;
                    rec.alpha_share = alpha_share;
                    rec.hash = hash;
                    rec.stage = stage;
                    r.ix.upsert(rec);
                    finished = true;
                    changed = true;
                }
            }
            JobOut::Gone { .. } => {
                if let Some(st) = r.rec(&rel).map(|x| x.stage) {
                    finished = matches!(st, Stage::Listed | Stage::Meta);
                    r.ix.remove(&rel);
                    changed = true;
                }
            }
        }
        r.enqueue(&rel);
        if finished {
            self.done += 1;
        }
        if changed {
            self.mark_changed(slot);
        }
    }

    /// 在线的根，聚焦的在前。
    fn order(&self) -> Vec<usize> {
        // 懒建索引只在当前文件夹里搜索时才有，总排在前面。
        let focused = |r: &Root| {
            matches!(r.ix.kind, RootKind::Dir)
                || self
                    .focus
                    .iter()
                    .any(|f| paths::contains(&r.ix.root, f) || paths::contains(f, &r.ix.root))
        };
        let live = || {
            self.roots
                .iter()
                .enumerate()
                .filter_map(|(i, r)| r.as_ref().filter(|r| r.online).map(|r| (i, r)))
        };
        let mut out: Vec<usize> = live().filter(|(_, r)| focused(r)).map(|x| x.0).collect();
        out.extend(live().filter(|(_, r)| !focused(r)).map(|x| x.0));
        out
    }

    /// 先清空全部根的元数据段（含在途的），再派特征段。
    fn next_job(&mut self) -> Option<(bool, Job)> {
        let order = self.order();
        for &slot in &order {
            if let Some(job) = self.root_mut(slot).and_then(|r| r.pop(slot, true)) {
                return Some((true, job));
            }
        }
        if self.meta_inflight > 0 {
            return None;
        }
        for &slot in &order {
            if let Some(job) = self.root_mut(slot).and_then(|r| r.pop(slot, false)) {
                return Some((false, job));
            }
        }
        None
    }

    /// 在途任务至多与工作线程数相同，其余留在队列里，聚焦变化随时生效。
    fn dispatch(&mut self) {
        while self.inflight < self.workers {
            let Some((meta, job)) = self.next_job() else {
                break;
            };
            if self.jobs.send((self.epoch, job)).is_err() {
                break;
            }
            self.inflight += 1;
            if meta {
                self.meta_inflight += 1;
            }
        }
    }

    fn next_deadline(&self) -> Option<Instant> {
        let progress = self.progress_due.then(|| {
            self.progress_at
                .map_or_else(Instant::now, |t| t + PROGRESS_EVERY)
        });
        let rescan = self
            .roots
            .iter()
            .flatten()
            .filter(|r| r.online && r.watch_failed)
            .filter_map(|r| r.rescan_at)
            .min();
        [
            self.save_at,
            self.changed_at,
            progress,
            rescan,
            self.smart_at,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    fn tick(&mut self, now: Instant) {
        let due: Vec<usize> = self
            .roots
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                r.as_ref().is_some_and(|r| {
                    r.online && r.watch_failed && r.rescan_at.is_some_and(|t| t <= now)
                })
            })
            .map(|(i, _)| i)
            .collect();
        for slot in due {
            let next = now + self.unwatched_rescan;
            if let Some(r) = self.root_mut(slot) {
                r.rescan_at = Some(next);
            }
            self.request_scan(slot);
        }
        if self.changed_at.is_some_and(|t| t <= now) {
            self.changed_at = None;
            let roots = std::mem::take(&mut self.changed).into_iter().collect();
            (self.emit)(SearchEvent::Changed { roots });
        }
        if self.smart_at.is_some_and(|t| t <= now) {
            self.smart_at = None;
            self.send_smart_counts();
        }
        if self.progress_due && self.progress_at.is_none_or(|t| t + PROGRESS_EVERY <= now) {
            self.send_progress(now);
        }
        if self.save_at.is_none() && self.roots.iter().flatten().any(|r| r.ix.dirty) {
            self.save_at = Some(now + self.save_delay);
        }
        if self.save_at.is_some_and(|t| t <= now) {
            self.save_all();
        }
    }

    fn send_progress(&mut self, now: Instant) {
        self.progress_due = false;
        let outstanding: u32 = self.roots.iter().flatten().map(Root::outstanding).sum();
        let (done, total) = (self.done, self.done + outstanding);
        let finished = done == total;
        // 一轮建完后 `done` 清零：`done > 0` 的完成总要发；没有新活的 0/0 不重复发。
        let repeat = self.last_progress.is_some_and(|p| {
            if finished {
                done == 0 && p.0 == p.1
            } else {
                p == (done, total)
            }
        });
        if !repeat {
            (self.emit)(SearchEvent::Progress { done, total });
            self.last_progress = Some((done, total));
            self.progress_at = Some(now);
            if finished {
                (self.emit)(SearchEvent::IndexState(self.status()));
            }
        }
        if finished {
            self.done = 0;
        }
    }

    fn save_all(&mut self) {
        self.save_at = None;
        // 缓存目录本身没了（被清掉）就不写，免得把它重新建出来。
        if !self.dir.parent().is_some_and(Path::is_dir) {
            return;
        }
        let mut dirs = false;
        for r in self.roots.iter_mut().flatten() {
            if r.ix.dirty && store::save(&self.dir, &r.ix).is_ok() {
                r.ix.dirty = false;
                dirs |= matches!(r.ix.kind, RootKind::Dir);
            }
        }
        if dirs {
            store::prune_dirs(&self.dir, DIR_KEEP);
        }
    }

    fn on_rebuild(&mut self) {
        self.epoch += 1;
        self.done = 0;
        self.save_at = None;
        if let Ok(rd) = std::fs::read_dir(&self.dir) {
            for e in rd.flatten() {
                if e.file_type().is_ok_and(|t| t.is_file()) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        self.dir_used = None;
        self.reconciled = None;
        for slot in 0..self.roots.len() {
            if self
                .root(slot)
                .is_some_and(|r| matches!(r.ix.kind, RootKind::Dir))
            {
                // 懒建索引下一次查询时按目录会话的条目重建。
                self.roots[slot] = None;
                self.mark_changed(slot);
                continue;
            }
            let Some(r) = self.root_mut(slot) else {
                continue;
            };
            // 标注镜像不在索引文件里，换新索引时带过去。
            let mut ix = Index::new(r.ix.root.clone(), r.ix.kind.clone());
            for (k, a) in &r.ix.annots {
                ix.set_annot(k, a.clone());
            }
            r.ix = ix;
            r.clear_queues();
            r.inflight.clear();
            let online = r.online;
            self.mark_changed(slot);
            if online {
                self.scan(slot);
            }
        }
        self.progress_due = true;
    }

    fn query(&self, req: QueryReq) -> QueryResp {
        let mut out = QueryResp::default();
        let merged = self.ranked(req, &mut out);
        out.hits = merged
            .into_iter()
            .filter_map(|(slot, h)| {
                let ix = &self.root(slot)?.ix;
                let rel = &ix.recs[h.rel_idx as usize].rel;
                Some((self.registry.register(&join_rel(&ix.root, rel)), h.score))
            })
            .collect();
        out
    }

    /// 记下素材库里一条记录的改名（懒建的目录索引不记）。
    fn log_rename(&mut self, slot: usize, from: &str, to: &str) {
        let Some(RootKind::Lib { uid }) = self.root(slot).map(|r| &r.ix.kind) else {
            return;
        };
        let uid = uid.clone();
        self.rename_seq += 1;
        self.renames
            .push_back((self.rename_seq, uid, from.to_string(), to.to_string()));
        while self.renames.len() > RENAME_LOG {
            self.renames.pop_front();
        }
    }

    fn session_row(&self, slot: usize, i: usize) -> Option<SessionRow> {
        let ix = &self.root(slot)?.ix;
        let RootKind::Lib { uid } = &ix.kind else {
            return None;
        };
        let rec = ix.recs.get(i)?;
        Some(SessionRow {
            uid: uid.clone(),
            rel: rec.rel.clone(),
            path: join_rel(&ix.root, &rec.rel),
            size: rec.size,
            mtime_ms: rec.mtime_ms,
            w: rec.w,
            h: rec.h,
            shot_ms: rec.shot_ms,
        })
    }

    fn session_query(&self, req: SessionReq) -> SessionResp {
        let SessionReq {
            query,
            keep,
            since,
            fixed,
        } = req;
        let scope = query.scope.clone();
        let mut counts = QueryResp::default();
        let merged = if fixed {
            Vec::new()
        } else {
            self.ranked(query, &mut counts)
        };
        let hits = merged
            .into_iter()
            .filter_map(|(slot, h)| Some((self.session_row(slot, h.rel_idx as usize)?, h.score)))
            .collect();
        let later: Vec<&(u64, String, String, String)> =
            self.renames.iter().filter(|(n, ..)| *n > since).collect();
        let kept = keep
            .into_iter()
            .map(|(uid, mut rel)| {
                for (_, u, from, to) in &later {
                    if *u == uid && *from == rel {
                        rel.clone_from(to);
                    }
                }
                let slot = self.lib_slot(&uid)?;
                let r = self.root(slot).filter(|r| r.online)?;
                let in_scope = scope.roots.iter().any(|(s, prefix, exclude)| {
                    *s == slot
                        && prefix.as_deref().is_none_or(|p| query::under(&rel, p))
                        && !exclude.iter().any(|p| query::under(&rel, p))
                        && (!scope.direct
                            || rel.rsplit_once('/').map_or("", |(d, _)| d)
                                == prefix.as_deref().unwrap_or("").trim_end_matches('/'))
                });
                if !in_scope {
                    return None;
                }
                let i = *r.ix.by_rel.get(&rel)?;
                self.session_row(slot, i as usize)
            })
            .collect();
        SessionResp {
            hits,
            kept,
            pending: counts.pending,
            offline: counts.offline,
            cursor: self.rename_seq,
        }
    }

    /// 在范围里求值并跨索引合并排好（`out` 里累计 `pending` 与 `offline`）。
    fn ranked(&self, req: QueryReq, out: &mut QueryResp) -> Vec<(usize, Hit)> {
        let similar = req.similar.is_some();
        let c = query::compile_with(&req.query, req.clock, req.similar);
        let mut lists: Vec<Vec<(usize, Hit)>> = Vec::new();
        for (slot, prefix, exclude) in &req.scope.roots {
            let Some(r) = self.root(*slot) else {
                continue;
            };
            if !r.online {
                out.offline += 1;
                continue;
            }
            let mut ev =
                query::eval_scoped(&r.ix, &c, prefix.as_deref(), exclude, req.scope.direct);
            out.pending += ev.pending;
            query::rank(&r.ix, &c, &mut ev.hits);
            lists.push(ev.hits.into_iter().map(|h| (*slot, h)).collect());
        }
        // 各索引已各自排好；跨索引按分数、再按文件名合并，相似时合并后再截断。
        let key = |x: &(usize, Hit)| {
            let ix = &self.roots[x.0].as_ref().expect("查询期间根不变").ix;
            let i = x.1.rel_idx as usize;
            (&ix.folded[i].name, &ix.recs[i].rel)
        };
        merge_ranked(
            lists,
            |a, b| {
                let ((na, ra), (nb, rb)) = (key(a), key(b));
                b.1.score
                    .cmp(&a.1.score)
                    .then_with(|| query::natural_cmp(na, nb))
                    .then_with(|| ra.cmp(rb))
                    .then_with(|| a.0.cmp(&b.0))
            },
            similar.then_some(SIMILAR_LIMIT),
        )
    }

    /// 路径所在的最深的根里的记录。
    fn rec_of(&self, path: &Path) -> Option<(PathBuf, Rec)> {
        let (r, rel) = self
            .roots
            .iter()
            .flatten()
            .filter_map(|r| Some((r, path.strip_prefix(&r.ix.root).ok()?)))
            .max_by_key(|(r, _)| r.ix.root.components().count())?;
        let rel = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        let i = *r.ix.by_rel.get(&rel)?;
        Some((r.ix.root.clone(), r.ix.recs[i as usize].clone()))
    }

    fn facets(&self, scope: &ResolvedScope) -> Facets {
        let mut acc = probe::FacetAcc::default();
        for (slot, prefix, exclude) in &scope.roots {
            if let Some(r) = self.root(*slot).filter(|r| r.online) {
                acc.add(&r.ix, prefix.as_deref(), exclude, scope.direct);
            }
        }
        acc.finish()
    }

    fn unwatched_count(&self) -> u32 {
        self.roots
            .iter()
            .flatten()
            .filter(|r| r.online && r.watch_failed)
            .count() as u32
    }

    /// “无法自动更新”的库数变了（失败、离线、移除、换根）就报一次状态。
    fn report_unwatched(&mut self) {
        let n = self.unwatched_count();
        if n != self.last_unwatched {
            self.last_unwatched = n;
            (self.emit)(SearchEvent::IndexState(self.status()));
        }
    }

    fn status(&self) -> IndexStatus {
        let (mut indexed, mut total) = (0u32, 0u32);
        let libs = self
            .roots
            .iter()
            .flatten()
            .filter(|r| r.online && matches!(r.ix.kind, RootKind::Lib { .. }));
        for r in libs {
            for rec in &r.ix.recs {
                total += 1;
                if matches!(rec.stage, Stage::Featured | Stage::Unreadable) {
                    indexed += 1;
                }
            }
        }
        let bytes = std::fs::read_dir(&self.dir)
            .map(|rd| {
                rd.flatten()
                    .filter_map(|e| e.metadata().ok())
                    .filter(|m| m.is_file())
                    .map(|m| m.len())
                    .sum()
            })
            .unwrap_or(0);
        IndexStatus {
            indexed,
            total,
            bytes,
            unwatched: self.unwatched_count(),
        }
    }

    fn folder_scope(
        &mut self,
        generation: u32,
        root: PathBuf,
        recursive: bool,
        version: u64,
        known: KnownFn,
    ) -> ResolvedScope {
        let direct = !recursive;
        let libs: Vec<(usize, PathBuf)> = self
            .roots
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                let r = r.as_ref()?;
                matches!(r.ix.kind, RootKind::Lib { .. }).then(|| (i, r.ix.root.clone()))
            })
            .collect();
        // 根在某个素材库里（含就是库根）：该库加目录前缀；用不着快照。
        if let Some((slot, lib_root)) = libs.iter().find(|(_, l)| paths::contains(l, &root)) {
            self.drop_dirs_inside(std::slice::from_ref(lib_root));
            let prefix = rel_after(lib_root, &root);
            if prefix.is_none() && root.components().count() != lib_root.components().count() {
                return ResolvedScope::default();
            }
            return ResolvedScope {
                roots: vec![(*slot, prefix, Vec::new())],
                direct,
            };
        }
        // 根下嵌着的素材库：从懒建索引里排除，各用库索引。
        let nested: Vec<(usize, String)> = libs
            .iter()
            .filter(|(_, l)| paths::contains(&root, l))
            .filter_map(|(i, l)| Some((*i, rel_after(&root, l)?)))
            .collect();
        let excluded: Vec<String> = nested.iter().map(|n| n.1.clone()).collect();
        let slot = self.dir_root(&root);
        let stamp = (generation, root.clone(), version);
        if self.reconciled.as_ref() != Some(&stamp)
            && let Some(known) = known()
        {
            self.reconcile_dir(slot, recursive, &excluded, known);
            self.reconciled = Some(stamp);
        }
        if self.dir_used.as_ref() != Some(&(generation, root.clone())) {
            // 这个目录会话第一次用到：标脏，写盘防抖写出时文件的修改时间就是最后使用时间。
            self.dir_used = Some((generation, root));
            if let Some(r) = self.root_mut(slot) {
                r.ix.dirty = true;
            }
        }
        let mut roots = vec![(slot, None, excluded)];
        if recursive {
            roots.extend(nested.into_iter().map(|(s, _)| (s, None, Vec::new())));
        }
        ResolvedScope { roots, direct }
    }

    /// 这个文件夹的懒建索引所在的根序号：内存里只留当前这一份，换了文件夹先把旧的写盘放掉。
    fn dir_root(&mut self, root: &Path) -> usize {
        let mut found = None;
        for slot in 0..self.roots.len() {
            let Some(r) = self.root(slot) else { continue };
            if !matches!(r.ix.kind, RootKind::Dir) {
                continue;
            }
            if r.ix.root == root {
                found = Some(slot);
                continue;
            }
            self.drop_dir(slot);
        }
        if let Some(slot) = found {
            return slot;
        }
        self.reconciled = None;
        let ix = store::load(&self.dir, &RootKind::Dir, root)
            .unwrap_or_else(|| Index::new(root.to_path_buf(), RootKind::Dir));
        self.roots.push(Some(Root::new(ix, true)));
        self.roots.len() - 1
    }

    /// 放掉一个懒建索引（脏了先写盘）。
    fn drop_dir(&mut self, slot: usize) {
        let Some(r) = self.root(slot) else { return };
        if r.ix.dirty && self.dir.parent().is_some_and(Path::is_dir) {
            let _ = store::save(&self.dir, &r.ix);
            store::prune_dirs(&self.dir, DIR_KEEP);
        }
        self.roots[slot] = None;
        self.reconciled = None;
        self.mark_changed(slot);
        self.progress_due = true;
    }

    /// 根落在这些素材库里的懒建索引都放掉：那里归库索引管。
    fn drop_dirs_inside(&mut self, lib_roots: &[PathBuf]) {
        for slot in 0..self.roots.len() {
            let inside = self.root(slot).is_some_and(|r| {
                matches!(r.ix.kind, RootKind::Dir)
                    && lib_roots.iter().any(|l| paths::contains(l, &r.ix.root))
            });
            if inside {
                self.drop_dir(slot);
            }
        }
    }

    /// 懒建索引按目录会话的条目核对：新的与变了的填成 `Listed` 入队，没变的不动，
    /// 范围里（不含子目录时只看根的直接下级）不在 `known` 里的与落进嵌套库里的删掉。
    /// 扫描还没完成（`known.complete` 为假）时快照只是已扫到的一部分：只新增与更新、不删，
    /// 等扫描完成后版本变了（`Done` 也算一条事件）再整份核对。
    fn reconcile_dir(
        &mut self,
        slot: usize,
        recursive: bool,
        excluded: &[String],
        known: KnownItems,
    ) {
        let KnownItems {
            items: known,
            complete,
        } = known;
        let out_dir = self.out_dir.clone();
        let Some(r) = self.root_mut(slot) else { return };
        let root = r.ix.root.clone();
        let skipped =
            |rel: &str| excluded.iter().any(|n| query::under(rel, n)) || in_output(rel, &out_dir);
        let mut seen = HashSet::with_capacity(known.len());
        let mut touched = false;
        for (_, path, m) in known {
            let Some(rel) = rel_after(&root, &path) else {
                continue;
            };
            if skipped(&rel) {
                continue;
            }
            let same = r
                .rec(&rel)
                .is_some_and(|x| x.size == m.size && x.mtime_ms == m.mtime_ms);
            if !same {
                let mut rec = Rec::listed(&rel, m.size, m.mtime_ms);
                (rec.w, rec.h, rec.shot_ms) = (m.w, m.h, m.shot_ms);
                r.ix.upsert(rec);
                touched = true;
            }
            r.enqueue(&rel);
            seen.insert(rel);
        }
        let gone: Vec<String> =
            r.ix.recs
                .iter()
                .filter(|x| {
                    let covered = recursive || !x.rel.contains('/');
                    skipped(&x.rel) || (complete && covered && !seen.contains(&x.rel))
                })
                .map(|x| x.rel.clone())
                .collect();
        for rel in &gone {
            r.ix.remove(rel);
            r.queued.remove(rel);
        }
        if touched || !gone.is_empty() {
            self.mark_changed(slot);
            self.progress_due = true;
        }
    }

    fn lib_scope(&self, uids: Option<Vec<String>>) -> ResolvedScope {
        let roots = self
            .roots
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                let RootKind::Lib { uid } = &r.as_ref()?.ix.kind else {
                    return None;
                };
                uids.as_ref()
                    .is_none_or(|u| u.contains(uid))
                    .then(|| (i, None, Vec::new()))
            })
            .collect();
        ResolvedScope {
            roots,
            direct: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::build::{run_features, run_meta};
    use crate::search::query::{Clock, SearchQuery};
    use crate::thumbs::ThumbCache;
    use glance_imaging::testkit::color_blocks;
    use serde_json::json;
    use std::path::Path;
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::{Duration, Instant};

    /// 测试用的执行器：记下每个任务（`m:` 元数据、`f:` 特征，后跟文件名），特征任务可暂停。
    struct Kit {
        lib: tempfile::TempDir,
        cache: tempfile::TempDir,
        registry: Arc<Registry>,
        log: Arc<Mutex<Vec<String>>>,
        paused: Arc<(Mutex<bool>, Condvar)>,
        panic_on: Arc<Mutex<Option<String>>>,
        /// `m:名字` / `f:名字`：该任务第一次执行前把文件改写一次（模拟列目录之后文件又变了）。
        rewrite_once: Arc<Mutex<HashSet<String>>>,
        save_delay: Duration,
    }

    type Events = Arc<Mutex<Vec<SearchEvent>>>;

    impl Kit {
        fn new() -> Kit {
            Kit {
                lib: tempfile::tempdir().unwrap(),
                cache: tempfile::tempdir().unwrap(),
                registry: Arc::new(Registry::default()),
                log: Arc::default(),
                paused: Arc::new((Mutex::new(false), Condvar::new())),
                panic_on: Arc::default(),
                rewrite_once: Arc::default(),
                save_delay: SAVE_DELAY,
            }
        }

        fn put(&self, rel: &str, rgb: [u8; 3], w: u32) {
            let p = self.lib.path().join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            let png = color_blocks(w, 24, &[([rgb[0], rgb[1], rgb[2], 255], 1.0)]);
            std::fs::write(p, png).unwrap();
        }

        fn runner(&self) -> Runner {
            let name = |p: &Path| p.file_name().unwrap().to_string_lossy().into_owned();
            let (log, panic_on) = (self.log.clone(), self.panic_on.clone());
            let (log2, paused) = (self.log.clone(), self.paused.clone());
            let (rw, rw2) = (self.rewrite_once.clone(), self.rewrite_once.clone());
            // 改写成更宽的同色图：大小变了。
            let rewrite = |rw: &Mutex<HashSet<String>>, key: String, p: &Path| {
                if rw.lock().unwrap().remove(&key) {
                    let png = color_blocks(77, 24, &[([255, 0, 0, 255], 1.0)]);
                    std::fs::write(p, png).unwrap();
                }
            };
            let thumbs = ThumbCache::new(self.cache.path().join("thumbs"));
            Runner {
                meta: Box::new(move |p| {
                    log.lock().unwrap().push(format!("m:{}", name(p)));
                    rewrite(&rw, format!("m:{}", name(p)), p);
                    if panic_on.lock().unwrap().as_deref() == Some(name(p).as_str()) {
                        panic!("测试里故意的 panic");
                    }
                    run_meta(p)
                }),
                features: Box::new(move |p| {
                    log2.lock().unwrap().push(format!("f:{}", name(p)));
                    rewrite(&rw2, format!("f:{}", name(p)), p);
                    let (m, cv) = &*paused;
                    let mut g = m.lock().unwrap();
                    while *g {
                        g = cv.wait(g).unwrap();
                    }
                    drop(g);
                    run_features(p, &thumbs, Decoder::SYSTEM)
                }),
                gate: Decoder::SYSTEM.gate,
            }
        }

        fn pause(&self, on: bool) {
            *self.paused.0.lock().unwrap() = on;
            self.paused.1.notify_all();
        }

        fn start(&self) -> (Handle, Events) {
            let events: Events = Arc::default();
            let ev = events.clone();
            let h = Handle::start_with(
                self.cache.path().to_path_buf(),
                self.registry.clone(),
                self.runner(),
                2,
                self.save_delay,
                Box::new(move |e| ev.lock().unwrap().push(e)),
            );
            (h, events)
        }

        fn libs(&self, online: bool) -> Vec<LibRoot> {
            vec![LibRoot {
                id: 7,
                uid: "L1".into(),
                root: self.lib.path().to_path_buf(),
                online,
            }]
        }

        fn log(&self) -> Vec<String> {
            self.log.lock().unwrap().clone()
        }

        fn glix(&self) -> std::path::PathBuf {
            store::index_dir(self.cache.path()).join("lib-L1.glix")
        }
    }

    fn wait(what: &str, mut ok: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !ok() {
            assert!(Instant::now() < end, "等不到：{what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// 等到 `from` 之后出现一条 `done == total == n` 的进度。
    fn wait_built(events: &Events, from: usize, n: u32) {
        wait(&format!("进度 {n}/{n}"), || {
            let g = events.lock().unwrap();
            g[from.min(g.len())..].contains(&SearchEvent::Progress { done: n, total: n })
        });
    }

    fn req(h: &Handle, q: serde_json::Value) -> QueryReq {
        let mut v = json!({"text": "", "scope": {"kind": "all"}});
        v.as_object_mut()
            .unwrap()
            .extend(q.as_object().unwrap().clone());
        QueryReq {
            query: serde_json::from_value::<SearchQuery>(v).unwrap(),
            clock: Clock {
                now_ms: 0,
                tz_offset_min: 0,
            },
            scope: h.libs_scope(None),
            similar: None,
        }
    }

    fn names(k: &Kit, r: &QueryResp) -> Vec<String> {
        let mut v: Vec<String> = r
            .hits
            .iter()
            .map(|(id, _)| {
                let p = k.registry.path(*id).unwrap();
                p.strip_prefix(k.lib.path())
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        v.sort();
        v
    }

    fn two(k: &Kit) {
        k.put("a_red.png", [255, 0, 0], 40);
        k.put("sub/b_blue.png", [0, 0, 255], 30);
    }

    #[test]
    fn builds_a_library_and_finds_by_name() {
        let k = Kit::new();
        two(&k);
        let (h, ev) = k.start();
        h.libraries(k.libs(true));
        wait_built(&ev, 0, 2);
        let r = h.query(req(&h, json!({"text": "red"})));
        assert_eq!(names(&k, &r), vec!["a_red.png"]);
        assert_eq!((r.pending, r.offline), (0, 0));
        let r = h.query(req(&h, json!({"text": "blue"})));
        assert_eq!(names(&k, &r), vec!["sub/b_blue.png"]);
        let s = h.status();
        assert_eq!((s.indexed, s.total), (2, 2));
        let mut log = k.log();
        log.sort();
        assert_eq!(
            log,
            ["f:a_red.png", "f:b_blue.png", "m:a_red.png", "m:b_blue.png"]
        );
    }

    #[test]
    fn metadata_comes_before_features() {
        let k = Kit::new();
        for (i, rgb) in [[255, 0, 0], [0, 0, 255], [0, 200, 0], [250, 250, 0]]
            .into_iter()
            .enumerate()
        {
            k.put(&format!("d{i}/p{i}.png"), rgb, 20 + i as u32);
        }
        k.pause(true);
        let (h, ev) = k.start();
        h.libraries(k.libs(true));
        wait("元数据都过完、特征开始", || {
            let log = k.log();
            log.iter().filter(|l| l.starts_with("m:")).count() == 4
                && log.iter().any(|l| l.starts_with("f:"))
        });
        let log = k.log();
        let first_f = log.iter().position(|l| l.starts_with("f:")).unwrap();
        assert!(
            log[first_f..].iter().all(|l| l.starts_with("f:")),
            "{log:?}"
        );
        // 尺寸已可判；颜色条件算不命中、计入 pending。
        let r = h.query(req(&h, json!({"size": {"short": [20, null]}})));
        assert_eq!(
            names(&k, &r),
            vec!["d0/p0.png", "d1/p1.png", "d2/p2.png", "d3/p3.png"]
        );
        assert_eq!(r.pending, 0);
        let red =
            json!({"colors": [{"target": {"preset": "red"}, "closeness": 0.5, "minShare": 0.3}]});
        let r = h.query(req(&h, red.clone()));
        assert!(r.hits.is_empty());
        assert_eq!(r.pending, 4);
        k.pause(false);
        wait_built(&ev, 0, 4);
        let r = h.query(req(&h, red));
        assert_eq!(names(&k, &r), vec!["d0/p0.png"]);
        assert_eq!(r.pending, 0);
    }

    #[test]
    fn restart_reads_the_index_and_dispatches_nothing() {
        let k = Kit::new();
        two(&k);
        let (h, ev) = k.start();
        h.libraries(k.libs(true));
        wait_built(&ev, 0, 2);
        h.flush(Duration::from_secs(5));
        assert!(k.glix().is_file());
        drop(h);
        k.log.lock().unwrap().clear();
        let (h, ev) = k.start();
        h.libraries(k.libs(true));
        wait("重启后的进度", || {
            ev.lock()
                .unwrap()
                .iter()
                .any(|e| matches!(e, SearchEvent::Progress { done, total } if done == total))
        });
        assert!(k.log().is_empty(), "{:?}", k.log());
        let r = h.query(req(&h, json!({"text": "blue"})));
        assert_eq!(names(&k, &r), vec!["sub/b_blue.png"]);
    }

    #[test]
    fn rewritten_file_is_the_only_one_rebuilt_after_restart() {
        let k = Kit::new();
        two(&k);
        let (h, ev) = k.start();
        h.libraries(k.libs(true));
        wait_built(&ev, 0, 2);
        h.flush(Duration::from_secs(5));
        drop(h);
        k.log.lock().unwrap().clear();
        k.put("a_red.png", [0, 255, 0], 64);
        let (h, ev) = k.start();
        h.libraries(k.libs(true));
        wait_built(&ev, 0, 1);
        assert_eq!(k.log(), ["m:a_red.png", "f:a_red.png"]);
        let r = h.query(req(&h, json!({"size": {"long": [60, null]}})));
        assert_eq!(names(&k, &r), vec!["a_red.png"]);
    }

    #[test]
    fn broken_index_file_is_rebuilt_in_full() {
        let k = Kit::new();
        two(&k);
        let (h, ev) = k.start();
        h.libraries(k.libs(true));
        wait_built(&ev, 0, 2);
        h.flush(Duration::from_secs(5));
        drop(h);
        let mut b = std::fs::read(k.glix()).unwrap();
        let mid = b.len() / 2;
        b[mid] ^= 0xFF;
        std::fs::write(k.glix(), b).unwrap();
        k.log.lock().unwrap().clear();
        let (h, ev) = k.start();
        h.libraries(k.libs(true));
        wait_built(&ev, 0, 2);
        assert_eq!(k.log().len(), 4, "{:?}", k.log());
        drop(h);
    }

    #[test]
    fn rebuild_deletes_files_and_builds_again() {
        let k = Kit::new();
        two(&k);
        let (h, ev) = k.start();
        h.libraries(k.libs(true));
        wait_built(&ev, 0, 2);
        h.flush(Duration::from_secs(5));
        assert!(k.glix().is_file());
        let mark = ev.lock().unwrap().len();
        h.rebuild();
        // `status` 有回信：此前的 `rebuild` 已处理完。
        h.status();
        assert!(!k.glix().exists());
        wait_built(&ev, mark, 2);
        h.flush(Duration::from_secs(5));
        assert!(k.glix().is_file());
        assert_eq!(k.log().len(), 8, "{:?}", k.log());
        let r = h.query(req(&h, json!({"text": "red"})));
        assert_eq!(names(&k, &r), vec!["a_red.png"]);
    }

    #[test]
    fn flush_writes_the_index_file() {
        let mut k = Kit::new();
        k.save_delay = Duration::from_secs(3600);
        two(&k);
        let (h, ev) = k.start();
        h.libraries(k.libs(true));
        wait_built(&ev, 0, 2);
        assert!(!k.glix().exists(), "防抖期内不该写盘");
        h.flush(Duration::from_secs(5));
        assert!(k.glix().is_file());
        assert!(h.status().bytes > 0);
    }

    #[test]
    fn panicking_job_counts_as_unreadable_and_is_not_retried() {
        let k = Kit::new();
        two(&k);
        *k.panic_on.lock().unwrap() = Some("a_red.png".into());
        let (h, ev) = k.start();
        h.libraries(k.libs(true));
        wait_built(&ev, 0, 2);
        // 读不出的图仍能按文件名找到；它没有特征任务。
        let r = h.query(req(&h, json!({"text": "red"})));
        assert_eq!(names(&k, &r), vec!["a_red.png"]);
        assert!(!k.log().contains(&"f:a_red.png".to_string()));
        h.flush(Duration::from_secs(5));
        drop(h);
        k.log.lock().unwrap().clear();
        let (h, ev) = k.start();
        h.libraries(k.libs(true));
        wait("重启后的进度", || {
            ev.lock()
                .unwrap()
                .iter()
                .any(|e| matches!(e, SearchEvent::Progress { done, total } if done == total))
        });
        assert!(k.log().is_empty(), "{:?}", k.log());
    }

    #[test]
    fn skips_hidden_dirs_and_the_batch_output_dir() {
        let k = Kit::new();
        two(&k);
        k.put(".glance/x.png", [1, 2, 3], 8);
        k.put("sub/_GLANCE_OUTPUT/y.png", [1, 2, 3], 8);
        k.put("_glance_output/z.png", [1, 2, 3], 8);
        let (h, ev) = k.start();
        h.set_output_dir("_glance_output".into());
        h.libraries(k.libs(true));
        wait_built(&ev, 0, 2);
        assert_eq!(h.status().total, 2);
    }

    #[test]
    fn offline_library_is_not_scanned_and_is_counted() {
        let k = Kit::new();
        two(&k);
        let (h, _ev) = k.start();
        h.libraries(k.libs(false));
        let r = h.query(req(&h, json!({"text": "red"})));
        assert!(r.hits.is_empty());
        assert_eq!(r.offline, 1);
        assert!(k.log().is_empty());
        assert_eq!(h.status().total, 0);
    }

    #[test]
    fn focused_root_goes_first() {
        let k = Kit::new();
        let other = tempfile::tempdir().unwrap();
        for i in 0..3 {
            let p = other.path().join(format!("o{i}.png"));
            std::fs::write(p, color_blocks(8, 8, &[([9, 9, 9, 255], 1.0)])).unwrap();
        }
        k.put("k0.png", [1, 1, 1], 8);
        k.put("k1.png", [1, 1, 1], 8);
        k.pause(true);
        let (h, ev) = k.start();
        let mut libs = vec![LibRoot {
            id: 8,
            uid: "L0".into(),
            root: other.path().to_path_buf(),
            online: true,
        }];
        libs.extend(k.libs(true));
        h.libraries(libs);
        // 两条工作线程都卡在特征任务上，余下 3 个在队列里。
        wait("两个特征任务在途", || {
            k.log().iter().filter(|l| l.starts_with("f:")).count() == 2
        });
        h.focus(vec![k.lib.path().join("sub")]);
        h.status();
        k.pause(false);
        wait_built(&ev, 0, 5);
        let log = k.log();
        let rest: Vec<&String> = log.iter().filter(|l| l.starts_with("f:")).skip(2).collect();
        let first_o = rest
            .iter()
            .position(|l| l.starts_with("f:o"))
            .unwrap_or(rest.len());
        assert!(
            rest[first_o..].iter().all(|l| l.starts_with("f:o")),
            "聚焦的库应排在前面：{log:?}"
        );
    }

    #[test]
    fn file_changed_after_listing_is_read_a_bounded_number_of_times() {
        let k = Kit::new();
        two(&k);
        // a 在读元数据前、b 在读特征前被改写一次。
        k.rewrite_once
            .lock()
            .unwrap()
            .extend(["m:a_red.png".to_string(), "f:b_blue.png".to_string()]);
        let (h, ev) = k.start();
        h.libraries(k.libs(true));
        wait_built(&ev, 0, 2);
        std::thread::sleep(Duration::from_millis(300));
        let mut log = k.log();
        log.sort();
        // a：元数据、特征各一次；b：特征读到新文件后退回重读元数据，共两轮。
        assert_eq!(
            log,
            [
                "f:a_red.png",
                "f:b_blue.png",
                "f:b_blue.png",
                "m:a_red.png",
                "m:b_blue.png",
                "m:b_blue.png"
            ]
        );
        // 索引里是改写后的尺寸。
        let r = h.query(req(&h, json!({"size": {"long": [77, null]}})));
        assert_eq!(names(&k, &r), vec!["a_red.png", "sub/b_blue.png"]);
    }

    #[test]
    fn index_thread_survives_a_panicking_message() {
        let k = Kit::new();
        two(&k);
        let (h, ev) = k.start();
        h.panic_for_test();
        h.libraries(k.libs(true));
        wait_built(&ev, 0, 2);
        let r = h.query(req(&h, json!({"text": "red"})));
        assert_eq!(names(&k, &r), vec!["a_red.png"]);
    }

    #[test]
    fn recording_keeps_its_dir_until_the_thread_is_done() {
        let (h, _ev) = Handle::recording();
        assert_eq!(h.status().total, 0);
        drop(h);
    }

    #[test]
    fn merge_keeps_each_list_order_and_truncates() {
        // (分数, 名字, 列表内序号)：列表内的次序不因跨列表比较而打乱。
        let a = vec![(9, "b", 0), (5, "z", 1), (5, "a", 2)];
        let b = vec![(9, "a", 0), (5, "m", 1)];
        let cmp =
            |x: &(u32, &str, u32), y: &(u32, &str, u32)| y.0.cmp(&x.0).then_with(|| x.1.cmp(y.1));
        let m = merge_ranked(vec![a.clone(), b.clone()], cmp, None);
        assert_eq!(
            m,
            vec![
                (9, "a", 0),
                (9, "b", 0),
                (5, "m", 1),
                (5, "z", 1),
                (5, "a", 2)
            ]
        );
        let m = merge_ranked(vec![a, b], cmp, Some(3));
        assert_eq!(m.len(), 3);
    }

    // ---------- 标注镜像 ----------

    use crate::search::mirror::{AnnotLite, Mirror};

    fn tagged(t: &str) -> AnnotLite {
        AnnotLite {
            tags: vec![t.to_string()],
            ..Default::default()
        }
    }

    fn hit_names(h: &Handle, k: &Kit, text: &str) -> Vec<String> {
        let mut v: Vec<String> = h
            .query(req(h, json!({ "text": text })))
            .hits
            .iter()
            .map(|(id, _)| {
                k.registry
                    .path(*id)
                    .unwrap()
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        v.sort();
        v
    }

    #[test]
    fn mirror_delta_makes_tag_searchable_and_remove_undoes_it() {
        let k = Kit::new();
        two(&k);
        let (h, ev) = k.start();
        h.libraries(k.libs(true));
        wait_built(&ev, 0, 2);
        h.mirror(Mirror::Delta {
            uid: "L1".into(),
            upserts: vec![("a_red.png".into(), tagged("角色设定"))],
            removes: vec![],
        });
        assert_eq!(hit_names(&h, &k, "角色设定"), vec!["a_red.png"]);
        h.mirror(Mirror::Delta {
            uid: "L1".into(),
            upserts: vec![],
            removes: vec!["a_red.png".into()],
        });
        assert!(hit_names(&h, &k, "角色设定").is_empty());
        wait("Changed", || {
            ev.lock()
                .unwrap()
                .iter()
                .any(|e| matches!(e, SearchEvent::Changed { .. }))
        });
    }

    #[test]
    fn mirror_lib_replaces_everything() {
        let k = Kit::new();
        two(&k);
        let (h, ev) = k.start();
        h.libraries(k.libs(true));
        wait_built(&ev, 0, 2);
        h.mirror(Mirror::Delta {
            uid: "L1".into(),
            upserts: vec![("a_red.png".into(), tagged("旧标"))],
            removes: vec![],
        });
        h.mirror(Mirror::Lib {
            uid: "L1".into(),
            root: k.lib.path().to_path_buf(),
            items: vec![("sub/b_blue.png".into(), tagged("新标"))],
        });
        assert!(hit_names(&h, &k, "旧标").is_empty());
        assert_eq!(hit_names(&h, &k, "新标"), vec!["b_blue.png"]);
    }

    #[test]
    fn mirror_before_library_list_is_applied_when_list_arrives() {
        let k = Kit::new();
        two(&k);
        let (h, ev) = k.start();
        h.mirror(Mirror::Lib {
            uid: "L1".into(),
            root: k.lib.path().to_path_buf(),
            items: vec![("a_red.png".into(), tagged("先到"))],
        });
        h.libraries(k.libs(true));
        wait_built(&ev, 0, 2);
        assert_eq!(hit_names(&h, &k, "先到"), vec!["a_red.png"]);
    }

    #[test]
    fn mirror_of_offline_library_is_not_in_results() {
        let k = Kit::new();
        two(&k);
        let (h, _ev) = k.start();
        h.libraries(k.libs(false));
        h.mirror(Mirror::Delta {
            uid: "L1".into(),
            upserts: vec![("a_red.png".into(), tagged("离线标"))],
            removes: vec![],
        });
        let r = h.query(req(&h, json!({"text": "离线标"})));
        assert!(r.hits.is_empty());
        assert_eq!(r.offline, 1);
    }

    #[test]
    fn mirror_lib_gone_deletes_index_files() {
        let k = Kit::new();
        two(&k);
        let (h, ev) = k.start();
        h.libraries(k.libs(true));
        wait_built(&ev, 0, 2);
        h.flush(Duration::from_secs(5));
        assert!(k.glix().exists());
        h.libraries(Vec::new());
        h.mirror(Mirror::LibGone { uid: "L1".into() });
        h.status();
        assert!(!k.glix().exists());
        assert!(!k.glix().with_extension("glpt").exists());
    }

    // ---- 监听与路径提示（任务 15）----

    fn lib_path(k: &Kit, rel: &str) -> PathBuf {
        k.lib.path().join(rel)
    }

    fn recs(h: &Handle) -> Vec<Rec> {
        h.dump("L1")
    }

    fn rec_of(h: &Handle, rel: &str) -> Option<Rec> {
        recs(h).into_iter().find(|r| r.rel == rel)
    }

    fn built(k: &Kit) -> (Handle, Events) {
        let (h, ev) = k.start();
        h.libraries(k.libs(true));
        wait_built(&ev, 0, 2);
        (h, ev)
    }

    #[test]
    fn renamed_hint_keeps_features_and_derives_no_new_jobs() {
        let k = Kit::new();
        two(&k);
        let (h, _ev) = built(&k);
        let before = rec_of(&h, "a_red.png").unwrap();
        assert!(!before.colors.is_empty() && before.stage == Stage::Featured);
        let jobs = k.log().len();
        std::fs::rename(lib_path(&k, "a_red.png"), lib_path(&k, "c_crimson.png")).unwrap();
        h.hints(vec![FsHint::Renamed {
            from: lib_path(&k, "a_red.png"),
            to: lib_path(&k, "c_crimson.png"),
        }]);
        let r = h.query(req(&h, json!({"text": "red"})));
        assert!(names(&k, &r).is_empty(), "旧路径查不到");
        let r = h.query(req(&h, json!({"text": "crimson"})));
        assert_eq!(names(&k, &r), vec!["c_crimson.png"]);
        let after = rec_of(&h, "c_crimson.png").unwrap();
        assert_eq!(after.hash, before.hash);
        assert_eq!(after.stage, Stage::Featured);
        assert_eq!(k.log().len(), jobs, "没有重新派任务");
    }

    #[test]
    fn touched_new_file_is_queued_and_found() {
        let k = Kit::new();
        two(&k);
        let (h, ev) = built(&k);
        let from = ev.lock().unwrap().len();
        k.put("sub/d_green.png", [0, 255, 0], 50);
        h.hints(vec![FsHint::Touched(lib_path(&k, "sub/d_green.png"))]);
        wait_built(&ev, from, 1);
        let r = h.query(req(&h, json!({"text": "green"})));
        assert_eq!(names(&k, &r), vec!["sub/d_green.png"]);
        assert_eq!(
            rec_of(&h, "sub/d_green.png").unwrap().stage,
            Stage::Featured
        );
    }

    #[test]
    fn touched_unchanged_file_is_not_read_again() {
        let k = Kit::new();
        two(&k);
        let (h, _ev) = built(&k);
        let jobs = k.log().len();
        h.hints(vec![
            FsHint::Touched(lib_path(&k, "a_red.png")),
            FsHint::Touched(lib_path(&k, "sub/b_blue.png")),
        ]);
        h.status();
        assert_eq!(k.log().len(), jobs);
    }

    #[test]
    fn touched_rewritten_file_is_read_again() {
        let k = Kit::new();
        two(&k);
        let (h, ev) = built(&k);
        let from = ev.lock().unwrap().len();
        k.put("a_red.png", [255, 0, 0], 99);
        h.hints(vec![FsHint::Touched(lib_path(&k, "a_red.png"))]);
        wait_built(&ev, from, 1);
        assert_eq!(rec_of(&h, "a_red.png").unwrap().w, 99);
    }

    #[test]
    fn removed_file_and_removed_directory_leave_the_index() {
        let k = Kit::new();
        two(&k);
        k.put("sub/deep/c_cyan.png", [0, 255, 255], 20);
        let (h, ev) = k.start();
        h.libraries(k.libs(true));
        wait_built(&ev, 0, 3);
        std::fs::remove_file(lib_path(&k, "a_red.png")).unwrap();
        h.hints(vec![FsHint::Touched(lib_path(&k, "a_red.png"))]);
        let r = h.query(req(&h, json!({"text": "red"})));
        assert!(names(&k, &r).is_empty());
        std::fs::remove_dir_all(lib_path(&k, "sub")).unwrap();
        h.hints(vec![FsHint::Touched(lib_path(&k, "sub"))]);
        let r = h.query(req(&h, json!({})));
        assert!(names(&k, &r).is_empty(), "目录没了，下面的都删");
    }

    #[test]
    fn renamed_directory_moves_its_records_with_features() {
        let k = Kit::new();
        two(&k);
        let (h, _ev) = built(&k);
        let before = rec_of(&h, "sub/b_blue.png").unwrap();
        std::fs::rename(lib_path(&k, "sub"), lib_path(&k, "moved")).unwrap();
        h.hints(vec![FsHint::Renamed {
            from: lib_path(&k, "sub"),
            to: lib_path(&k, "moved"),
        }]);
        let r = h.query(req(&h, json!({"text": "blue"})));
        assert_eq!(names(&k, &r), vec!["moved/b_blue.png"]);
        assert_eq!(rec_of(&h, "moved/b_blue.png").unwrap().hash, before.hash);
        assert_eq!(k.log().len(), 4);
    }

    #[test]
    fn renamed_into_a_skipped_place_leaves_the_index() {
        let k = Kit::new();
        two(&k);
        let (h, _ev) = built(&k);
        std::fs::create_dir_all(lib_path(&k, ".hidden")).unwrap();
        std::fs::rename(lib_path(&k, "a_red.png"), lib_path(&k, ".hidden/a_red.png")).unwrap();
        h.hints(vec![FsHint::Renamed {
            from: lib_path(&k, "a_red.png"),
            to: lib_path(&k, ".hidden/a_red.png"),
        }]);
        assert!(rec_of(&h, "a_red.png").is_none());
        assert!(rec_of(&h, ".hidden/a_red.png").is_none());
    }

    #[test]
    fn hints_outside_every_online_library_are_ignored() {
        let k = Kit::new();
        two(&k);
        let other = tempfile::tempdir().unwrap();
        std::fs::write(other.path().join("x.png"), b"x").unwrap();
        let (h, _ev) = built(&k);
        let jobs = k.log().len();
        h.hints(vec![
            FsHint::Touched(other.path().join("x.png")),
            FsHint::Renamed {
                from: other.path().join("x.png"),
                to: other.path().join("y.png"),
            },
        ]);
        h.status();
        assert_eq!(recs(&h).len(), 2);
        assert_eq!(k.log().len(), jobs);
    }

    #[test]
    fn hints_for_an_offline_library_change_nothing() {
        let k = Kit::new();
        two(&k);
        let (h, _ev) = k.start();
        h.libraries(k.libs(false));
        h.hints(vec![FsHint::Touched(lib_path(&k, "a_red.png"))]);
        h.status();
        assert!(recs(&h).is_empty());
        assert!(k.log().is_empty());
    }

    #[test]
    fn listed_hint_drops_vanished_children_only() {
        let k = Kit::new();
        two(&k);
        let (h, _ev) = built(&k);
        std::fs::remove_file(lib_path(&k, "sub/b_blue.png")).unwrap();
        k.put("sub/new.png", [1, 2, 3], 10);
        h.hints(vec![FsHint::Listed(lib_path(&k, "sub"))]);
        h.status();
        assert!(rec_of(&h, "sub/b_blue.png").is_none());
        assert!(rec_of(&h, "sub/new.png").is_none(), "Listed 只删不增");
        assert!(rec_of(&h, "a_red.png").is_some());
    }

    fn start_unwatched(k: &Kit, every: Duration) -> (Handle, Events) {
        let events: Events = Arc::default();
        let ev = events.clone();
        let h = Handle::start_full(
            k.cache.path().to_path_buf(),
            k.registry.clone(),
            k.runner(),
            2,
            k.save_delay,
            WatchMode::Failing,
            every,
            Box::new(move |e| ev.lock().unwrap().push(e)),
        );
        (h, events)
    }

    #[test]
    fn failed_watcher_is_counted_and_the_tree_is_rescanned_periodically() {
        let k = Kit::new();
        two(&k);
        let (h, ev) = start_unwatched(&k, Duration::from_millis(100));
        h.libraries(k.libs(true));
        wait_built(&ev, 0, 2);
        wait("监听失败计数", || h.status().unwatched == 1);
        let from = ev.lock().unwrap().len();
        k.put("e_new.png", [9, 9, 9], 33);
        wait_built(&ev, from, 1);
        let r = h.query(req(&h, json!({"text": "new"})));
        assert_eq!(names(&k, &r), vec!["e_new.png"]);
        std::fs::remove_file(lib_path(&k, "e_new.png")).unwrap();
        wait("定时核对删掉消失的文件", || {
            rec_of(&h, "e_new.png").is_none()
        });
        // 离线后不再计数
        h.libraries(k.libs(false));
        assert_eq!(h.status().unwatched, 0);
    }

    #[test]
    fn healthy_or_unstarted_watch_is_not_counted_as_unwatched() {
        let k = Kit::new();
        two(&k);
        let (h, ev) = k.start();
        h.libraries(k.libs(true));
        wait_built(&ev, 0, 2);
        assert_eq!(h.status().unwatched, 0);
    }

    #[test]
    fn scan_after_a_panicked_scan_still_runs() {
        use std::sync::atomic::{AtomicUsize, Ordering as O};
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        fn flaky(root: &Path, out: &str) -> Option<Vec<(String, u64, i64)>> {
            if CALLS.fetch_add(1, O::SeqCst) == 0 {
                panic!("测试里故意的 panic");
            }
            list(root, out)
        }
        let k = Kit::new();
        two(&k);
        let events: Events = Arc::default();
        let ev = events.clone();
        let h = Handle::spawn(
            k.cache.path().to_path_buf(),
            k.registry.clone(),
            k.runner(),
            2,
            Opts {
                save_delay: k.save_delay,
                watch: WatchMode::Failing,
                unwatched_rescan: Duration::from_millis(100),
                lister: flaky,
            },
            Box::new(move |e| ev.lock().unwrap().push(e)),
            None,
        );
        h.libraries(k.libs(true));
        // 第一次核对 panic，之后的定时核对仍能把库建起来。
        wait_built(&events, 0, 2);
        assert_eq!(h.dump("L1").len(), 2);
    }

    #[test]
    fn unwatched_dropping_to_zero_is_reported() {
        let k = Kit::new();
        two(&k);
        let (h, ev) = start_unwatched(&k, Duration::from_secs(60));
        let states = |ev: &Events| {
            ev.lock()
                .unwrap()
                .iter()
                .filter_map(|e| match e {
                    SearchEvent::IndexState(s) => Some(s.unwatched),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        h.libraries(k.libs(true));
        wait("失败时报 1", || states(&ev).contains(&1));
        h.libraries(k.libs(false));
        wait("离线后报回 0", || {
            states(&ev).last() == Some(&0) && states(&ev).contains(&1)
        });
        h.libraries(k.libs(true));
        wait("再上线又报 1", || states(&ev).last() == Some(&1));
        h.libraries(Vec::new());
        wait("移除后报回 0", || states(&ev).last() == Some(&0));
    }

    // ---- “当前文件夹”范围（任务 16）----

    /// 像目录会话那样列出 `root` 下的图片并登记（含子目录与否）。
    fn known_of(k: &Kit, root: &Path, recursive: bool) -> Vec<(FileId, PathBuf, EntryMeta)> {
        let mut out = Vec::new();
        scan::scan(root, recursive, &AtomicBool::new(false), &mut |batch| {
            for e in batch {
                let m = EntryMeta {
                    size: e.size,
                    mtime_ms: e.mtime_ms,
                    ..Default::default()
                };
                out.push((k.registry.register(&e.path), e.path, m));
            }
        });
        out
    }

    fn scoped(q: serde_json::Value, scope: ResolvedScope) -> QueryReq {
        let mut v = json!({"text": "", "scope": {"kind": "folder"}});
        v.as_object_mut()
            .unwrap()
            .extend(q.as_object().unwrap().clone());
        QueryReq {
            query: serde_json::from_value::<SearchQuery>(v).unwrap(),
            clock: Clock {
                now_ms: 0,
                tz_offset_min: 0,
            },
            scope,
            similar: None,
        }
    }

    /// 每次都当快照变了（版本号递增），照旧核对。
    fn folder(h: &Handle, k: &Kit, root: &Path, recursive: bool) -> ResolvedScope {
        static VERSION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let v = VERSION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let known = known_of(k, root, recursive);
        h.folder_scope(
            1,
            root.to_path_buf(),
            recursive,
            v,
            Box::new(move || {
                Some(KnownItems {
                    items: known,
                    complete: true,
                })
            }),
        )
    }

    fn red() -> serde_json::Value {
        json!({"colors": [{"target": {"preset": "red"}, "closeness": 0.5, "minShare": 0.3}]})
    }

    fn dir_files(k: &Kit) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(store::index_dir(k.cache.path()))
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|n| n.starts_with("dir-") && n.ends_with(".glix"))
                    .collect()
            })
            .unwrap_or_default();
        v.sort();
        v
    }

    #[test]
    fn folder_scope_builds_a_lazy_index_names_first_colors_later() {
        let k = Kit::new();
        two(&k);
        k.pause(true);
        let (h, ev) = k.start();
        let root = k.lib.path();
        let scope = folder(&h, &k, root, true);
        // 第一次查：文件名条件立即有结果。
        let r = h.query(scoped(json!({"text": "red"}), scope.clone()));
        assert_eq!(names(&k, &r), vec!["a_red.png"]);
        // 颜色条件要等特征：不命中、计入 pending。
        let r = h.query(scoped(red(), scope.clone()));
        assert!(r.hits.is_empty());
        assert!(r.pending > 0, "{r:?}");
        k.pause(false);
        wait_built(&ev, 0, 2);
        let scope = folder(&h, &k, root, true);
        let r = h.query(scoped(red(), scope));
        assert_eq!(names(&k, &r), vec!["a_red.png"]);
        assert_eq!(r.pending, 0);
        // 不含子目录：只取根的直接下级。
        let scope = folder(&h, &k, root, false);
        let r = h.query(scoped(json!({"text": "png"}), scope));
        assert_eq!(names(&k, &r), vec!["a_red.png"]);
        // 建好的索引写进了 dir-*.glix。
        h.flush(Duration::from_secs(5));
        assert_eq!(dir_files(&k).len(), 1);
    }

    #[test]
    fn folder_scope_partial_snapshot_keeps_records_until_the_scan_is_done() {
        let k = Kit::new();
        two(&k);
        let (h, ev) = k.start();
        let root = k.lib.path();
        let full = known_of(&k, root, true);
        let ask = |v: u64, items: Vec<(FileId, PathBuf, EntryMeta)>, complete: bool| {
            h.folder_scope(
                1,
                root.to_path_buf(),
                true,
                v,
                Box::new(move || Some(KnownItems { items, complete })),
            )
        };
        ask(1, full.clone(), true);
        wait_built(&ev, 0, 2);
        // 刷新后扫描还在进行：快照里只有 a_red，b_blue 还没扫到。
        let partial: Vec<_> = full
            .iter()
            .filter(|x| x.1.ends_with("a_red.png"))
            .cloned()
            .collect();
        let scope = ask(2, partial.clone(), false);
        let r = h.query(scoped(json!({"text": "png"}), scope.clone()));
        assert_eq!(names(&k, &r), vec!["a_red.png", "sub/b_blue.png"]);
        let r = h.query(scoped(
            json!({"colors": [{"target": {"preset": "blue"}, "closeness": 0.5, "minShare": 0.3}]}),
            scope,
        ));
        assert_eq!(names(&k, &r), vec!["sub/b_blue.png"]);
        assert_eq!(r.pending, 0, "已建好的特征还在：{r:?}");
        assert_eq!(k.log().iter().filter(|l| l.starts_with("f:")).count(), 2);
        // 扫描完成的快照里仍没有 b_blue：这时才删。
        let scope = ask(3, partial, true);
        let r = h.query(scoped(json!({"text": "png"}), scope));
        assert_eq!(names(&k, &r), vec!["a_red.png"]);
    }

    #[test]
    fn folder_scope_with_a_nested_library_uses_the_library_index() {
        let k = Kit::new();
        k.put("alpha.png", [255, 0, 0], 20);
        k.put("ref/beta.png", [0, 0, 255], 30);
        let (h, ev) = k.start();
        h.libraries(vec![LibRoot {
            id: 7,
            uid: "L1".into(),
            root: k.lib.path().join("ref"),
            online: true,
        }]);
        wait_built(&ev, 0, 1);
        let from = ev.lock().unwrap().len();
        let scope = folder(&h, &k, k.lib.path(), true);
        wait_built(&ev, from, 1);
        let scope2 = folder(&h, &k, k.lib.path(), true);
        assert_eq!(scope, scope2);
        let r = h.query(scoped(json!({"text": "alpha"}), scope.clone()));
        assert_eq!(names(&k, &r), vec!["alpha.png"]);
        let r = h.query(scoped(json!({"text": "beta"}), scope.clone()));
        assert_eq!(names(&k, &r), vec!["ref/beta.png"]);
        let r = h.query(scoped(json!({"text": "png"}), scope.clone()));
        assert_eq!(names(&k, &r), vec!["alpha.png", "ref/beta.png"]);
        assert_eq!(r.pending, 0);
        // beta 的元数据与特征只在库索引里建了一次。
        let log = k.log();
        for what in ["m:beta.png", "f:beta.png", "m:alpha.png", "f:alpha.png"] {
            assert_eq!(
                log.iter().filter(|l| *l == what).count(),
                1,
                "{what}: {log:?}"
            );
        }
        // 标签条件只命中库里的图。
        h.mirror(Mirror::Delta {
            uid: "L1".into(),
            upserts: vec![("beta.png".into(), tagged("参考"))],
            removes: vec![],
        });
        let r = h.query(scoped(
            json!({"tags": {"names": ["参考"], "mode": "all"}}),
            scope.clone(),
        ));
        assert_eq!(names(&k, &r), vec!["ref/beta.png"]);
        let r = h.query(scoped(json!({"tags": {"none": true}}), scope));
        assert!(r.hits.is_empty(), "库外的图不满足“没有标签”");
    }

    #[test]
    fn folder_scope_root_inside_a_library_is_that_library_and_prefix() {
        let k = Kit::new();
        two(&k);
        let (h, ev) = k.start();
        h.libraries(k.libs(true));
        wait_built(&ev, 0, 2);
        let scope = folder(&h, &k, &k.lib.path().join("sub"), true);
        assert_eq!(scope.roots.len(), 1);
        assert_eq!(scope.roots[0].1.as_deref(), Some("sub"));
        let r = h.query(scoped(json!({"text": "png"}), scope));
        assert_eq!(names(&k, &r), vec!["sub/b_blue.png"]);
        // 没有懒建任何 Dir 索引。
        h.flush(Duration::from_secs(5));
        assert!(dir_files(&k).is_empty());
    }

    #[test]
    fn folder_scope_keeps_only_the_eight_most_recent_dir_indexes() {
        let mut k = Kit::new();
        k.save_delay = Duration::from_millis(50);
        let (h, _ev) = k.start();
        let mut roots = Vec::new();
        for i in 0..9 {
            let rel = format!("f{i}/p{i}.png");
            k.put(&rel, [10, 10, 10], 10);
            let root = k.lib.path().join(format!("f{i}"));
            folder(&h, &k, &root, true);
            roots.push(root);
            std::thread::sleep(Duration::from_millis(20));
        }
        let newest = store::file_name(&RootKind::Dir, &roots[8]);
        let oldest = store::file_name(&RootKind::Dir, &roots[0]);
        // 第一次用到时不在索引线程上同步写，交给写盘防抖；写出（改名到位）与随后的清理之间
        // 会短暂看到 9 份，所以等最终状态。
        wait("最新的写出、最旧的删掉、只剩 8 份", || {
            let files = dir_files(&k);
            files.len() == 8 && files.contains(&newest) && !files.contains(&oldest)
        });
        // 稳定：之后不会再多出来或少掉。
        std::thread::sleep(Duration::from_millis(200));
        let files = dir_files(&k);
        assert_eq!(files.len(), 8, "{files:?}");
        assert!(files.contains(&newest) && !files.contains(&oldest));
    }

    #[test]
    fn folder_scope_dir_index_follows_hints_for_its_root() {
        let k = Kit::new();
        two(&k);
        let (h, ev) = k.start();
        let scope = folder(&h, &k, k.lib.path(), true);
        wait_built(&ev, 0, 2);
        let (from, to) = (lib_path(&k, "a_red.png"), lib_path(&k, "a_crimson.png"));
        std::fs::rename(&from, &to).unwrap();
        h.hints(vec![FsHint::Renamed { from, to }]);
        let r = h.query(scoped(red(), scope));
        assert_eq!(names(&k, &r), vec!["a_crimson.png"]);
        assert_eq!(r.pending, 0, "改名沿用特征");
        assert_eq!(k.log().iter().filter(|l| l.starts_with("f:")).count(), 2);
    }

    #[test]
    fn folder_scope_library_registered_over_a_dir_index_gets_its_hints() {
        let k = Kit::new();
        two(&k);
        let (h, ev) = k.start();
        // 先在普通文件夹 sub 里搜索过：内存里留下 sub 的懒建索引。
        folder(&h, &k, &k.lib.path().join("sub"), true);
        wait_built(&ev, 0, 1);
        // 之后把上级登记成素材库。
        let from = ev.lock().unwrap().len();
        h.libraries(k.libs(true));
        wait_built(&ev, from, 2);
        let (old, new) = (
            lib_path(&k, "sub/b_blue.png"),
            lib_path(&k, "sub/b_navy.png"),
        );
        std::fs::rename(&old, &new).unwrap();
        h.hints(vec![FsHint::Renamed { from: old, to: new }]);
        assert_eq!(hit_names(&h, &k, "navy"), vec!["b_navy.png"]);
        assert!(hit_names(&h, &k, "b_blue").is_empty());
    }

    #[test]
    fn folder_scope_skips_the_snapshot_when_it_is_unchanged_or_unneeded() {
        let k = Kit::new();
        two(&k);
        let (h, _ev) = k.start();
        let root = k.lib.path().to_path_buf();
        let calls = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let ask = |g: u32, v: u64, root: &Path| {
            let (c, known) = (calls.clone(), known_of(&k, root, true));
            h.folder_scope(
                g,
                root.to_path_buf(),
                true,
                v,
                Box::new(move || {
                    c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    Some(KnownItems {
                        items: known,
                        complete: true,
                    })
                }),
            )
        };
        let n = || calls.load(std::sync::atomic::Ordering::SeqCst);
        let s1 = ask(1, 1, &root);
        assert_eq!(n(), 1);
        // 同一会话、快照版本没变：不取快照、不核对，范围照旧。
        assert_eq!(ask(1, 1, &root), s1);
        assert_eq!(n(), 1);
        assert_eq!(ask(1, 2, &root), s1);
        assert_eq!(n(), 2);
        assert_eq!(ask(2, 2, &root), s1);
        assert_eq!(n(), 3);
        // 根在素材库里：用不着快照。
        h.libraries(k.libs(true));
        ask(2, 3, &root.join("sub"));
        assert_eq!(n(), 3);
        // 快照取不到（会话已换）：照样回范围，不核对。
        let s = h.folder_scope(3, root.join("sub"), true, 9, Box::new(|| None));
        assert_eq!(s.roots.len(), 1);
    }

    // ---- 智能文件夹的计数（Task 19） ----

    /// 存盘样子的智能文件夹：`q` 里的 `scope` 是 [`smart::SavedScope`]（库用 `libUid`）。
    fn smart(id: u32, q: serde_json::Value) -> SavedFolder {
        let mut v = json!({"text": "", "scope": {"kind": "all"}});
        v.as_object_mut()
            .unwrap()
            .extend(q.as_object().unwrap().clone());
        serde_json::from_value(json!({"id": id, "name": format!("f{id}"), "query": v})).unwrap()
    }

    fn last_counts(ev: &Events) -> Vec<(u32, u32)> {
        ev.lock()
            .unwrap()
            .iter()
            .rev()
            .find_map(|e| match e {
                SearchEvent::SmartCounts { items } => {
                    Some(items.iter().map(|c| (c.id, c.count)).collect())
                }
                _ => None,
            })
            .unwrap_or_default()
    }

    #[test]
    fn smart_counts_follow_hints_and_annotations() {
        let k = Kit::new();
        two(&k);
        let (h, ev) = k.start();
        h.set_smart_delay(Duration::from_millis(60));
        h.smart_folders(vec![
            smart(1, json!({"tags": {"none": true}})),
            smart(
                2,
                json!({"scope": {"kind": "lib", "libUid": "L1", "dir": "sub"}, "tags": {"none": true}}),
            ),
            smart(3, json!({"scope": {"kind": "lib", "libUid": "gone"}})),
        ]);
        h.libraries(k.libs(true));
        wait_built(&ev, 0, 2);
        wait("初始计数", || {
            last_counts(&ev) == [(1, 2), (2, 1), (3, 0)]
        });
        assert!(ev.lock().unwrap().iter().any(|e| matches!(
            e,
            SearchEvent::SmartFolders { items } if items.len() == 3
        )));
        // 收进一张无标签的新图（只经提示投递）。
        k.put("sub/d_green.png", [0, 255, 0], 50);
        h.hints(vec![FsHint::Touched(lib_path(&k, "sub/d_green.png"))]);
        wait("无标签加一", || {
            last_counts(&ev) == [(1, 3), (2, 2), (3, 0)]
        });
        // 给一张图打标签：未打标签的少一张。
        h.mirror(Mirror::Delta {
            uid: "L1".into(),
            upserts: vec![("a_red.png".into(), tagged("角色"))],
            removes: vec![],
        });
        wait("标注后减一", || {
            last_counts(&ev) == [(1, 2), (2, 2), (3, 0)]
        });
    }

    #[test]
    fn smart_folders_are_sent_with_the_current_library_ids() {
        let k = Kit::new();
        let (h, ev) = k.start();
        let wire = |ev: &Events| {
            ev.lock()
                .unwrap()
                .iter()
                .rev()
                .find_map(|e| match e {
                    SearchEvent::SmartFolders { items } => Some(
                        items
                            .iter()
                            .map(|f| (f.id, f.query.scope.clone(), f.missing))
                            .collect::<Vec<_>>(),
                    ),
                    _ => None,
                })
                .unwrap_or_default()
        };
        let lib = |id: u32| crate::search::query::Scope::Lib {
            id: crate::library::model::LibraryId(id),
            dir: Some("sub".into()),
        };
        h.smart_folders(vec![smart(
            1,
            json!({"scope": {"kind": "lib", "libUid": "L1", "dir": "sub"}}),
        )]);
        // 库清单还没到：不认识这个 uid，标为失效、编号为 0。
        wait("失效", || wire(&ev) == [(1, lib(0), true)]);
        h.libraries(k.libs(true));
        wait("换成当次编号", || wire(&ev) == [(1, lib(7), false)]);
        // 移除后撤销：同一个库拿到新编号，智能文件夹跟着换。
        let mut libs = k.libs(true);
        libs[0].id = 8;
        h.libraries(libs);
        wait("跟着新编号", || wire(&ev) == [(1, lib(8), false)]);
        // 库清单没变：不重发。
        let n = |ev: &Events| {
            ev.lock()
                .unwrap()
                .iter()
                .filter(|e| matches!(e, SearchEvent::SmartFolders { .. }))
                .count()
        };
        let before = n(&ev);
        let mut libs = k.libs(true);
        libs[0].id = 8;
        h.libraries(libs);
        h.flush(Duration::from_secs(5));
        assert_eq!(n(&ev), before);
    }

    #[test]
    fn smart_counts_are_debounced_and_not_resent_when_unchanged() {
        let k = Kit::new();
        two(&k);
        let (h, ev) = k.start();
        h.set_smart_delay(Duration::from_millis(60));
        h.smart_folders(vec![smart(1, json!({}))]);
        h.libraries(k.libs(true));
        wait_built(&ev, 0, 2);
        wait("初始计数", || last_counts(&ev) == [(1, 2)]);
        let n = |ev: &Events| {
            ev.lock()
                .unwrap()
                .iter()
                .filter(|e| matches!(e, SearchEvent::SmartCounts { .. }))
                .count()
        };
        let before = n(&ev);
        // 标注变了但这个文件夹的数没变：不再发。
        h.mirror(Mirror::Delta {
            uid: "L1".into(),
            upserts: vec![("a_red.png".into(), tagged("x"))],
            removes: vec![],
        });
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(n(&ev), before);
    }

    #[test]
    fn smart_counts_command_and_resend_after_changes() {
        let k = Kit::new();
        two(&k);
        let (h, ev) = k.start();
        h.set_smart_delay(Duration::from_millis(60));
        // 还没算过：空。
        assert!(h.smart_counts().is_empty());
        h.smart_folders(vec![smart(1, json!({}))]);
        h.libraries(k.libs(true));
        wait_built(&ev, 0, 2);
        wait("初始计数", || last_counts(&ev) == [(1, 2)]);
        let sent = |ev: &Events| {
            ev.lock()
                .unwrap()
                .iter()
                .filter(|e| matches!(e, SearchEvent::SmartCounts { .. }))
                .count()
        };
        assert_eq!(h.smart_counts(), vec![SmartCount { id: 1, count: 2 }]);
        // 时区偏移变了：数没变也要重发。
        let n = sent(&ev);
        h.smart_tz(480);
        wait("时区后重发", || sent(&ev) > n);
        // 清单重发（同样的清单）：也重发。
        let n = sent(&ev);
        h.smart_folders(vec![smart(1, json!({}))]);
        wait("清单后重发", || sent(&ev) > n);
        assert_eq!(h.smart_counts(), vec![SmartCount { id: 1, count: 2 }]);
    }
}
