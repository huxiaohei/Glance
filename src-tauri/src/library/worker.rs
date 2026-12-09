//! 唯一的标注工作线程 `glance-library`（设计 6.1）与对外的 `Handle`。

use super::follow::Change;
use super::model::LibraryId;
use super::paths::LibError;
use super::types::*;
use crate::catalog::reconcile::FsHint;
use crate::catalog::registry::{FileId, Registry};
use crate::collect::queue::QueueRecord;
use crate::fileops::undo::UndoLog;
use crate::state::session::SessionStore;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub type Emit = Box<dyn Fn(LibraryEvent) + Send>;

pub(super) enum Msg {
    Notify(Vec<Change>),
    Hints(Vec<FsHint>),
    SessionOpened {
        generation: u32,
        root: PathBuf,
        recursive: bool,
        known: Vec<(u32, PathBuf)>,
    },
    SessionClosed(u32),
    /// 搜索会话：（库编号，显示名）与会话里的 `(FileId, 路径)`。
    SessionOpenedVirtual {
        generation: u32,
        libs: Vec<(LibraryId, String)>,
        files: Vec<(u32, PathBuf)>,
    },
    AnnotsFor(u32, Vec<(u32, PathBuf)>),
    SessionLibs(Sender<Vec<LibraryRoot>>),
    UndoAnnot(u64, Sender<Result<usize, ()>>),
    ReAdd(u64, Sender<bool>),
    Flush(Instant, Sender<()>),
    List(Sender<Vec<LibraryInfo>>),
    Add(AddPath, Sender<Result<LibraryInfo, LibError>>),
    Remove(LibraryId, Sender<Option<u64>>),
    SetDefault(LibraryId, Sender<()>),
    Inbox(Sender<String>),
    SetInbox(String, Sender<Result<String, LibError>>),
    Get(FileId, Sender<Option<AnnotFull>>),
    Edit(Vec<FileId>, EditOp, Option<u64>, Sender<EditResult>),
    Tags(Option<LibraryId>, Sender<Vec<TagInfo>>),
    TagRename(String, String, Sender<TagOpResult>),
    TagDelete(String, Sender<TagOpResult>),
    Poke,
    NoteThumbs(PathBuf, Vec<String>, u64),
    /// 收件进程写下的待登记记录（队列文件路径与内容）与本次启动的时刻：
    /// `ms` 不早于它的记录是运行中新到的（逐条判断）。
    Collected(Vec<(PathBuf, QueueRecord)>, i64),
    InboxUnread(Sender<u32>),
    InboxSeen,
    InboxPath(Sender<Option<PathBuf>>),
    GuardedDirs(Sender<Option<Vec<PathBuf>>>),
    /// 测试用：让工作线程在处理消息时 panic。
    #[cfg(test)]
    Panic,
}

#[derive(Clone)]
enum Inner {
    Chan(Sender<Msg>),
    Rec {
        changes: Arc<Mutex<Vec<Change>>>,
        undos: Arc<Mutex<Vec<u64>>>,
        /// 收到的待登记记录：队列文件与是否运行中新到的。
        collected: Arc<Mutex<Vec<(PathBuf, bool)>>>,
        /// 测试给定的受保护目录。
        guarded: Arc<Mutex<Vec<PathBuf>>>,
    },
}

/// 工作线程的入口；Tauri 托管它。测试可用 `recording()` 得到只记录不处理的版本。
#[derive(Clone)]
pub struct Handle {
    inner: Inner,
}

impl Handle {
    #[allow(clippy::too_many_arguments)] // 接口按计划定：撤销日志与会话状态在启动时交给工作线程。
    pub fn start(
        config_dir: PathBuf,
        home: PathBuf,
        extra_forbidden: Vec<PathBuf>,
        registry: Arc<Registry>,
        lang_is_zh: bool,
        emit: Emit,
        undo: UndoLog,
        session: Arc<SessionStore>,
        started_ms: i64,
        search: Option<crate::search::Handle>,
    ) -> Handle {
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("glance-library".into())
            .spawn(move || {
                let mut w = super::state::Worker::new(
                    config_dir,
                    home,
                    extra_forbidden,
                    registry,
                    lang_is_zh,
                    emit,
                );
                w.undo = undo;
                w.session_store = session;
                w.started_ms = started_ms;
                w.search = search;
                run(w, rx);
            });
        if spawned.is_err() {
            // 线程起不来：返回一个什么也不做的入口，命令一律得到中性的结果。
            return Self::recording().0;
        }
        Handle {
            inner: Inner::Chan(tx),
        }
    }

    /// 只记录 `notify` 的内容（与 `undo_annot` 的编号），其余请求立刻返回中性的值。
    pub fn recording() -> (Handle, Arc<Mutex<Vec<Change>>>) {
        let changes = Arc::new(Mutex::new(Vec::new()));
        let h = Handle {
            inner: Inner::Rec {
                changes: changes.clone(),
                undos: Arc::new(Mutex::new(Vec::new())),
                collected: Arc::new(Mutex::new(Vec::new())),
                guarded: Arc::new(Mutex::new(Vec::new())),
            },
        };
        (h, changes)
    }

    /// 测试用：工作线程已退出（通道另一端已关）的入口。
    #[cfg(test)]
    pub fn disconnected() -> Handle {
        let (tx, _) = mpsc::channel();
        Handle {
            inner: Inner::Chan(tx),
        }
    }

    /// 测试用：给记录型入口指定受保护目录。
    #[cfg(test)]
    pub fn with_guarded(self, dirs: Vec<PathBuf>) -> Handle {
        if let Inner::Rec { guarded, .. } = &self.inner {
            *guarded.lock().unwrap() = dirs;
        }
        self
    }

    /// 记录型入口收到过的待登记记录（队列文件、是否运行中新到的），测试用。
    #[cfg(test)]
    pub(crate) fn recorded_collected(&self) -> Vec<(PathBuf, bool)> {
        match &self.inner {
            Inner::Rec { collected, .. } => collected.lock().unwrap().clone(),
            Inner::Chan(_) => Vec::new(),
        }
    }

    /// 记录型入口收到过的 `undo_annot` 编号（测试用）。
    #[cfg(test)]
    pub(crate) fn recorded_undos(&self) -> Vec<u64> {
        match &self.inner {
            Inner::Rec { undos, .. } => undos.lock().unwrap().clone(),
            Inner::Chan(_) => Vec::new(),
        }
    }

    fn send(&self, msg: Msg) {
        if let Inner::Chan(tx) = &self.inner {
            let _ = tx.send(msg);
        }
    }

    /// 发消息并等回信；记录型入口或线程已退出时返回 `fallback`。
    fn ask<T>(&self, make: impl FnOnce(Sender<T>) -> Msg, fallback: T) -> T {
        let Inner::Chan(tx) = &self.inner else {
            return fallback;
        };
        let (rtx, rrx) = mpsc::channel();
        if tx.send(make(rtx)).is_err() {
            return fallback;
        }
        rrx.recv().unwrap_or(fallback)
    }

    /// 不等回信。
    pub fn notify(&self, changes: Vec<Change>) {
        if changes.is_empty() {
            return;
        }
        match &self.inner {
            Inner::Rec { changes: rec, .. } => rec.lock().unwrap().extend(changes),
            Inner::Chan(_) => self.send(Msg::Notify(changes)),
        }
    }

    /// 监听器转来的路径提示；工作线程自己 `stat` 后换成 `Change`。不等回信，不阻塞会话线程。
    pub fn hints(&self, hints: Vec<FsHint>) {
        if !hints.is_empty() {
            self.send(Msg::Hints(hints));
        }
    }

    /// 目录扫描完成后：记下当前会话，发 `rootLibs`、核对涉及的素材库、发全量 `annots`。
    /// `known` 是这次扫描得到的 `(FileId, 路径)`；`recursive` 为假时只含根目录直接一层。不等回信。
    pub fn session_opened(
        &self,
        generation: u32,
        root: PathBuf,
        recursive: bool,
        known: Vec<(u32, PathBuf)>,
    ) {
        self.send(Msg::SessionOpened {
            generation,
            root,
            recursive,
            known,
        });
    }

    /// 代号早于 `generation` 的目录会话都已结束（又开始了新的打开）：线程里记着的会话代号更小就清掉，
    /// 之后收到的图照常计入收集箱未读数。更晚的会话（迟到的通知）不受影响。不等回信。
    pub fn session_closed(&self, generation: u32) {
        self.send(Msg::SessionClosed(generation));
    }

    /// 搜索会话（虚拟根）开始：记下会话，发 `rootLibs`（每个库一项，`rel` 是显示名）与 `files` 的全量 `annots`。
    /// 不核对、不计数；比当前会话旧的丢弃。不等回信。
    pub fn session_opened_virtual(
        &self,
        generation: u32,
        libs: Vec<(LibraryId, String)>,
        files: Vec<(u32, PathBuf)>,
    ) {
        self.send(Msg::SessionOpenedVirtual {
            generation,
            libs,
            files,
        });
    }

    /// 搜索会话的结果新增了这些图：补发它们的 `annots`（没有标注的不发）；`generation` 不是当前会话时不发。不等回信。
    pub fn annots_for(&self, generation: u32, files: Vec<(u32, PathBuf)>) {
        if !files.is_empty() {
            self.send(Msg::AnnotsFor(generation, files));
        }
    }

    /// 全部素材库的编号、`uid` 与根目录（清单顺序）。
    pub fn session_libs(&self) -> Vec<LibraryRoot> {
        self.ask(Msg::SessionLibs, Vec::new())
    }

    /// 还原快照；返回还原的键数，快照已不在时 `Err(())`。
    #[allow(clippy::result_unit_err)] // 接口按计划定：调用方只关心成没成。
    pub fn undo_annot(&self, snapshot: u64) -> Result<usize, ()> {
        if let Inner::Rec { undos, .. } = &self.inner {
            undos.lock().unwrap().push(snapshot);
            return Err(());
        }
        self.ask(|r| Msg::UndoAnnot(snapshot, r), Err(()))
    }

    /// 把“移除素材库”快照里的库重新登记。
    pub fn re_add(&self, snapshot: u64) -> bool {
        self.ask(|r| Msg::ReAdd(snapshot, r), false)
    }

    /// 把待补的指纹、后台计数与未写出的改动处理完，最多等 `timeout`。
    pub fn flush(&self, timeout: Duration) {
        let Inner::Chan(tx) = &self.inner else {
            return;
        };
        let (rtx, rrx) = mpsc::channel();
        if tx.send(Msg::Flush(Instant::now() + timeout, rtx)).is_ok() {
            let _ = rrx.recv_timeout(timeout + Duration::from_millis(200));
        }
    }

    pub fn list(&self) -> Vec<LibraryInfo> {
        self.ask(Msg::List, Vec::new())
    }

    pub fn add(&self, target: AddPath) -> Result<LibraryInfo, LibError> {
        self.ask(|r| Msg::Add(target, r), Err(LibError::Unavailable))
    }

    /// 返回快照号（供 `Step::Annot` 与 `Step::LibraryReAdd`）。
    pub fn remove(&self, id: LibraryId) -> Option<u64> {
        self.ask(|r| Msg::Remove(id, r), None)
    }

    pub fn set_default(&self, id: LibraryId) {
        self.ask(|r| Msg::SetDefault(id, r), ())
    }

    /// 收集箱名字。
    pub fn inbox(&self) -> String {
        self.ask(Msg::Inbox, String::new())
    }

    /// 改收集箱名字；返回去掉首尾空白后的新名字。
    pub fn set_inbox(&self, name: String) -> Result<String, LibError> {
        self.ask(|r| Msg::SetInbox(name, r), Err(LibError::Unavailable))
    }

    pub fn get(&self, id: FileId) -> Option<AnnotFull> {
        self.ask(|r| Msg::Get(id, r), None)
    }

    pub fn edit(&self, ids: Vec<FileId>, op: EditOp) -> EditResult {
        self.edit_into(ids, op, None)
    }

    /// 同 `edit`；`into` 是仍在的快照时，这次的旧值并进它（每个键只留第一次的旧值），返回它的号。
    pub fn edit_into(&self, ids: Vec<FileId>, op: EditOp, into: Option<u64>) -> EditResult {
        self.ask(|r| Msg::Edit(ids, op, into, r), EditResult::default())
    }

    pub fn tags(&self, lib: Option<LibraryId>) -> Vec<TagInfo> {
        self.ask(|r| Msg::Tags(lib, r), Vec::new())
    }

    pub fn tag_rename(&self, from: String, to: String) -> TagOpResult {
        self.ask(|r| Msg::TagRename(from, to, r), TagOpResult::default())
    }

    pub fn tag_delete(&self, name: String) -> TagOpResult {
        self.ask(|r| Msg::TagDelete(name, r), TagOpResult::default())
    }

    pub fn poke(&self) {
        self.send(Msg::Poke);
    }

    /// 前端打开 `root` 时的前几张缩略图键与张数；`root` 是某个素材库的根或默认库的收集箱才记下。不等回信。
    pub fn note_thumbs(&self, root: PathBuf, thumbs: Vec<String>, count: u64) {
        self.send(Msg::NoteThumbs(root, thumbs, count));
    }

    /// 交来待登记记录（按文件名排好序）；`started_ms` 是本次启动的时刻，
    /// 逐条按 `ms` 判断是不是运行中新到的。不等回信。记录型入口只记下来。
    pub fn collected(&self, items: Vec<(PathBuf, QueueRecord)>, started_ms: i64) {
        if items.is_empty() {
            return;
        }
        match &self.inner {
            Inner::Rec { collected, .. } => collected.lock().unwrap().extend(
                items
                    .into_iter()
                    .map(|(q, r)| (q, super::collected::is_live(&r, started_ms))),
            ),
            Inner::Chan(_) => self.send(Msg::Collected(items, started_ms)),
        }
    }

    /// 收集箱里还没看过的新图数（默认库换过时为 0）。
    pub fn inbox_unread(&self) -> u32 {
        self.ask(Msg::InboxUnread, 0)
    }

    /// 看过收集箱了：计数清零。
    pub fn inbox_seen(&self) {
        self.send(Msg::InboxSeen);
    }

    /// 默认素材库的收集箱路径（没有就建）；没有默认库、库不在或建不出来时为 `None`。
    pub fn inbox_path(&self) -> Option<PathBuf> {
        self.ask(Msg::InboxPath, None)
    }

    /// 文件夹改名与删除不许动的目录：全部已登记素材库的根（含离线的）加默认库的收集箱目录（不新建）。
    /// 工作线程问不到（通道断开）时为 `None`，调用方应按“不许动”处理。
    pub fn guarded_dirs(&self) -> Option<Vec<PathBuf>> {
        if let Inner::Rec { guarded, .. } = &self.inner {
            return Some(guarded.lock().unwrap().clone());
        }
        self.ask(Msg::GuardedDirs, None)
    }
}

/// 收件口轮询周期：驱动写盘防抖与定时外部检查。
const TICK: Duration = Duration::from_millis(250);

fn run(mut w: super::state::Worker, rx: Receiver<Msg>) {
    guarded(&mut w, |w| w.load_all());
    loop {
        let wait = if w.has_fp_work() {
            Duration::ZERO
        } else {
            TICK
        };
        match rx.recv_timeout(wait) {
            Ok(msg) => guarded(&mut w, |w| handle(w, msg)),
            // 一次只补一个指纹，补完回收件口看一眼：退出时的 Flush 与命令至多等一个文件。
            // 补之前先把用户的改动写出，免得一个很慢的文件（网盘、移动硬盘）把它们拖到退出之后。
            Err(RecvTimeoutError::Timeout) => guarded(&mut w, |w| {
                if w.has_unsaved_edits() {
                    w.write_dirty(true);
                }
                w.fill_fps(1);
            }),
            Err(RecvTimeoutError::Disconnected) => {
                guarded(&mut w, |w| w.write_dirty(true));
                return;
            }
        }
        guarded(&mut w, |w| w.tick());
    }
}

/// 兜住一步处理里的 panic：尽力把未写出的改动写盘，然后继续收消息，
/// 别让线程一死、之后所有命令都静默得到中性的结果。等回信的一方随消息里的回信口被丢掉而返回。
fn guarded(w: &mut super::state::Worker, f: impl FnOnce(&mut super::state::Worker)) {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    if catch_unwind(AssertUnwindSafe(|| f(w))).is_err() {
        let _ = catch_unwind(AssertUnwindSafe(|| w.write_dirty(true)));
    }
}

fn handle(w: &mut super::state::Worker, msg: Msg) {
    match msg {
        Msg::Notify(changes) => w.notify(&changes),
        Msg::Hints(hints) => w.hints(hints),
        Msg::SessionOpened {
            generation,
            root,
            recursive,
            known,
        } => w.session_opened(generation, root, recursive, known),
        Msg::SessionClosed(generation) => w.session_closed(generation),
        Msg::SessionOpenedVirtual {
            generation,
            libs,
            files,
        } => w.session_opened_virtual(generation, libs, files),
        Msg::AnnotsFor(generation, files) => w.annots_for(generation, &files),
        Msg::SessionLibs(r) => {
            let _ = r.send(w.session_libs());
        }
        Msg::UndoAnnot(n, r) => {
            let _ = r.send(w.undo_annot(n));
        }
        Msg::ReAdd(n, r) => {
            let _ = r.send(w.re_add(n));
        }
        Msg::Flush(deadline, r) => {
            w.flush(deadline);
            let _ = r.send(());
        }
        Msg::List(r) => {
            let _ = r.send(w.infos());
        }
        Msg::Add(AddPath::Abs(p), r) => {
            let _ = r.send(w.add(p));
        }
        Msg::Remove(id, r) => {
            let _ = r.send(w.remove(id));
        }
        Msg::SetDefault(id, r) => {
            w.set_default(id);
            let _ = r.send(());
        }
        Msg::Inbox(r) => {
            let _ = r.send(w.inbox());
        }
        Msg::SetInbox(name, r) => {
            let _ = r.send(w.set_inbox(&name));
        }
        Msg::Get(id, r) => {
            let _ = r.send(w.get(id));
        }
        Msg::Edit(ids, op, into, r) => {
            let _ = r.send(w.edit_into(&ids, &op, into));
        }
        Msg::Tags(lib, r) => {
            let _ = r.send(w.tags(lib));
        }
        Msg::TagRename(from, to, r) => {
            let _ = r.send(w.tag_rename(&from, &to));
        }
        Msg::TagDelete(name, r) => {
            let _ = r.send(w.tag_delete(&name));
        }
        Msg::Poke => w.external_check(),
        Msg::NoteThumbs(root, thumbs, count) => w.note_thumbs(&root, thumbs, count),
        Msg::Collected(items, started_ms) => w.collected(items, started_ms),
        Msg::InboxUnread(r) => {
            let _ = r.send(w.inbox_unread());
        }
        Msg::InboxSeen => w.inbox_seen(),
        Msg::InboxPath(r) => {
            let _ = r.send(w.inbox_path());
        }
        Msg::GuardedDirs(r) => {
            let _ = r.send(Some(w.guarded_dirs()));
        }
        #[cfg(test)]
        Msg::Panic => panic!("测试用的 panic"),
    }
}

#[cfg(test)]
pub(crate) mod testkit {
    use super::*;
    use crate::library::model::Items;
    use crate::library::store;
    use std::fs;
    use std::path::Path;

    /// 临时目录里的一个工作线程：`base` 是规范化后的根，配置目录与“主目录”都在它下面。
    pub(crate) struct Fx {
        pub _tmp: tempfile::TempDir,
        pub base: PathBuf,
        pub registry: Arc<Registry>,
        pub events: Arc<Mutex<Vec<LibraryEvent>>>,
        pub undo: UndoLog,
        pub session: Arc<SessionStore>,
        /// 本次启动的时刻（交给工作线程）。
        pub started_ms: i64,
        pub h: Handle,
        /// 只记录的索引线程入口：看素材库线程发给它的镜像与清单。
        pub search: crate::search::Handle,
        pub captured: crate::search::worker::Captured,
    }

    impl Fx {
        pub fn new() -> Self {
            Self::with_lang(true)
        }

        pub fn with_lang(zh: bool) -> Self {
            let tmp = tempfile::tempdir().unwrap();
            let base = fs::canonicalize(tmp.path()).unwrap();
            fs::create_dir_all(base.join("home")).unwrap();
            let registry = Arc::new(Registry::default());
            let events = Arc::new(Mutex::new(Vec::new()));
            let undo = UndoLog::default();
            let session = Arc::new(SessionStore::load(&base.join("config")));
            let (search, captured) = crate::search::Handle::capture();
            let mut fx = Fx {
                _tmp: tmp,
                base,
                registry,
                events,
                undo,
                session,
                started_ms: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_millis() as i64,
                h: Handle::recording().0,
                search,
                captured,
            };
            fx.h = fx.start(zh);
            fx
        }

        fn start(&self, zh: bool) -> Handle {
            let sink = self.events.clone();
            Handle::start(
                self.base.join("config"),
                self.base.join("home"),
                vec![self.base.join("config")],
                self.registry.clone(),
                zh,
                Box::new(move |ev| sink.lock().unwrap().push(ev)),
                self.undo.clone(),
                self.session.clone(),
                self.started_ms,
                Some(self.search.clone()),
            )
        }

        /// 新起一个读同一配置目录的工作线程（模拟重启）。
        pub fn restart(&mut self) {
            self.h.flush(Duration::from_secs(2));
            self.h = self.start(true);
        }

        /// 等登记时起的计数线程报回张数（不写盘）。它遍历根目录时 Windows 不让改名
        /// （os error 5），所以测试在挪走素材库根目录之前要先等它。
        pub fn wait_counted(&self) {
            let start = std::time::Instant::now();
            while self.h.list().iter().any(|l| l.count.is_none()) {
                assert!(
                    start.elapsed() < std::time::Duration::from_secs(2),
                    "计数线程应在 2 秒内报回"
                );
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }

        pub fn dir(&self, rel: &str) -> PathBuf {
            let p = self.base.join(rel);
            fs::create_dir_all(&p).unwrap();
            p
        }

        pub fn img(&self, rel: &str, bytes: &[u8]) -> FileId {
            let p = self.base.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, bytes).unwrap();
            self.registry.register(&p)
        }

        pub fn items(&self, lib: &Path) -> Items {
            let bytes = fs::read(lib.join(".glance").join(store::FILE)).unwrap();
            store::parse(&bytes).unwrap().items
        }

        pub fn events(&self) -> Vec<LibraryEvent> {
            self.events.lock().unwrap().clone()
        }

        pub fn tag(&self, ids: &[FileId], add: &[&str]) -> EditResult {
            self.h.edit(
                ids.to_vec(),
                EditOp::Tags {
                    add: add.iter().map(|s| s.to_string()).collect(),
                    remove: Vec::new(),
                },
            )
        }

        pub fn tags_of(&self, id: FileId) -> Vec<String> {
            self.h.get(id).map(|a| a.tags).unwrap_or_default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testkit::Fx;
    use super::*;
    use crate::library::model::{Items, Record};
    use crate::library::store::{self, Doc};
    use std::fs;
    use std::time::Instant;

    const SEC2: Duration = Duration::from_secs(2);

    fn now_ms() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64
    }

    #[test]
    fn add_tag_writes_after_debounce() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let id = fx.img("lib/a.png", b"aaa");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        let r = fx.tag(&[id], &["角色"]);
        assert_eq!(r.done, 1);
        assert!(r.snapshot.is_some());
        let main = lib.join(".glance").join(store::FILE);
        assert!(fs::read_to_string(&main).map_or(true, |s| !s.contains("角色")));
        fx.h.flush(SEC2);
        assert_eq!(fx.items(&lib)["a.png"].tags, vec!["角色"]);
    }

    #[test]
    fn undo_snapshot_restores_previous() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let id = fx.img("lib/a.png", b"a");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        let n = fx.tag(&[id], &["x"]).snapshot.unwrap();
        assert_eq!(fx.tags_of(id), vec!["x"]);
        assert_eq!(fx.h.undo_annot(n), Ok(1));
        assert!(fx.tags_of(id).is_empty());
        fx.h.flush(SEC2);
        let items = fx.items(&lib);
        assert!(items.get("a.png").is_none_or(|r| !r.has_content()));
    }

    #[test]
    fn only_last_four_snapshots_kept() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let id = fx.img("lib/a.png", b"a");
        fx.h.add(AddPath::Abs(lib)).unwrap();
        let snaps: Vec<u64> = (0..5)
            .map(|i| fx.tag(&[id], &[&format!("t{i}")]).snapshot.unwrap())
            .collect();
        assert_eq!(fx.h.undo_annot(snaps[0]), Err(()));
        assert_eq!(fx.h.undo_annot(snaps[4]), Ok(1));
        assert_eq!(fx.tags_of(id), vec!["t0", "t1", "t2", "t3"]);
    }

    #[test]
    fn external_change_is_merged_before_write() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let a = fx.img("lib/a.png", b"a");
        let b = fx.img("lib/b.png", b"bb");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        fx.tag(&[a], &["甲"]);
        fx.h.flush(SEC2);

        let main = lib.join(".glance").join(store::FILE);
        let mut doc = store::parse(&fs::read(&main).unwrap()).unwrap();
        doc.items.insert(
            "x.png".into(),
            Record {
                t: now_ms() + 100_000,
                tags: vec!["外部".into()],
                ..Default::default()
            },
        );
        fs::write(&main, store::to_json(&doc)).unwrap();

        fx.tag(&[b], &["乙"]);
        fx.h.flush(SEC2);
        let items = fx.items(&lib);
        assert_eq!(items["a.png"].tags, vec!["甲"]);
        assert_eq!(items["b.png"].tags, vec!["乙"]);
        assert_eq!(items["x.png"].tags, vec!["外部"]);
    }

    #[test]
    fn conflict_copy_is_merged_and_retired() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let c = fx.img("lib/c.png", b"c");
        let info = fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        let glance = lib.join(".glance");
        let mut items = Items::new();
        items.insert(
            "c.png".into(),
            Record {
                t: now_ms(),
                tags: vec!["冲突".into()],
                ..Default::default()
            },
        );
        let doc = Doc {
            format: store::FORMAT,
            uid: "other".into(),
            items,
        };
        fs::write(glance.join("annotations (1).json"), store::to_json(&doc)).unwrap();

        fx.h.poke();
        fx.h.flush(SEC2);
        assert_eq!(fx.tags_of(c), vec!["冲突"]);
        assert!(!glance.join("annotations (1).json").exists());
        assert!(glance.join("merged-annotations (1).json").exists());
        assert_eq!(fx.items(&lib)["c.png"].tags, vec!["冲突"]);
        assert!(fx.events().contains(&LibraryEvent::Notice {
            code: NoticeCode::Merged,
            library: info.id
        }));
    }

    #[test]
    fn annot_tags_on_offline_library_counts_as_not_in_library() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let id = fx.img("lib/a.png", b"a");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        fx.wait_counted();
        fs::rename(&lib, fx.base.join("moved")).unwrap();
        fx.h.poke();
        assert_eq!(fx.h.list()[0].state, LibStateWire::Offline);
        let r = fx.tag(&[id], &["x"]);
        assert_eq!(r.not_in_library, 1);
        assert_eq!(r.done, 0);
        assert_eq!(r.snapshot, None);
        fx.h.flush(SEC2);
        assert!(!lib.exists());
    }

    const K: [&str; 5] = [
        "00000000000000000000000000000001",
        "00000000000000000000000000000002",
        "00000000000000000000000000000003",
        "00000000000000000000000000000004",
        "00000000000000000000000000000005",
    ];

    fn keys() -> Vec<String> {
        K.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn note_thumbs_on_library_root_is_stored_and_emitted() {
        let mut fx = Fx::new();
        let lib = fx.dir("lib");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        fx.wait_counted();
        let libs_events = |fx: &Fx| {
            fx.events()
                .iter()
                .filter(|e| matches!(e, LibraryEvent::Libraries { .. }))
                .count()
        };
        let before = libs_events(&fx);
        fx.h.note_thumbs(lib.clone(), keys(), 5);
        let list = fx.h.list();
        assert_eq!(list[0].thumbs.len(), 4);
        assert_eq!(list[0].thumbs, keys()[..4].to_vec());
        assert!(libs_events(&fx) > before);
        fx.restart();
        assert_eq!(fx.h.list()[0].thumbs, keys()[..4].to_vec());
    }

    #[test]
    fn note_thumbs_on_subdir_is_ignored() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let sub = fx.dir("lib/sub");
        fx.h.add(AddPath::Abs(lib)).unwrap();
        fx.h.note_thumbs(sub, keys(), 5);
        fx.h.note_thumbs(fx.dir("other"), keys(), 5);
        assert!(fx.h.list()[0].thumbs.is_empty());
    }

    #[test]
    fn default_library_carries_inbox_card() {
        let mut fx = Fx::new();
        let l1 = fx.dir("l1");
        let l2 = fx.dir("l2");
        fx.h.add(AddPath::Abs(l1.clone())).unwrap();
        let i2 = fx.h.add(AddPath::Abs(l2.clone())).unwrap();
        fx.wait_counted();
        let list = fx.h.list();
        let card = list[0].inbox.clone().expect("默认库带收集箱");
        assert_eq!(PathBuf::from(&card.path), l1.join("收集箱"));
        assert_eq!(card.count, None);
        assert!(card.thumbs.is_empty());
        assert!(list[1].inbox.is_none(), "非默认库不带收集箱");

        fx.h.note_thumbs(l1.join("收集箱"), keys(), 7);
        let card = fx.h.list()[0].inbox.clone().unwrap();
        assert_eq!(card.thumbs, keys()[..4].to_vec());
        assert_eq!(card.count, Some(7));
        assert!(fx.h.list()[0].thumbs.is_empty(), "收集箱的缩略图不算库根的");
        fx.restart();
        let card = fx.h.list()[0].inbox.clone().unwrap();
        assert_eq!((card.thumbs.len(), card.count), (4, Some(7)));

        // 默认库换了：新默认库的收集箱从空开始，不沿用旧的。
        fx.h.set_default(LibraryId(i2.id));
        let list = fx.h.list();
        assert!(list[0].inbox.is_none());
        let card = list[1].inbox.clone().unwrap();
        assert_eq!(PathBuf::from(&card.path), l2.join("收集箱"));
        assert!(card.thumbs.is_empty() && card.count.is_none());

        // 收集箱改名：旧名字下记的作废。
        fx.h.note_thumbs(l2.join("收集箱"), keys(), 3);
        fx.h.set_inbox("网页".into()).unwrap();
        let card = fx.h.list()[1].inbox.clone().unwrap();
        assert_eq!(PathBuf::from(&card.path), l2.join("网页"));
        assert!(card.thumbs.is_empty() && card.count.is_none());
    }

    #[test]
    fn offline_library_keeps_live_records_after_poke() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let id = fx.img("lib/a.png", b"a");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        fx.tag(&[id], &["x"]);
        fx.h.flush(SEC2);
        let away = fx.base.join("away");
        fs::rename(&lib, &away).unwrap();
        fx.h.poke();
        assert_eq!(fx.h.list()[0].state, LibStateWire::Offline);
        fs::rename(&away, &lib).unwrap();
        fx.h.poke();
        assert_eq!(fx.h.list()[0].state, LibStateWire::Ready);
        assert_eq!(fx.tags_of(id), vec!["x"]);
        fx.h.flush(SEC2);
        let r = &fx.items(&lib)["a.png"];
        assert_eq!(r.tags, vec!["x"]);
        assert_eq!(r.gone, None);
    }

    #[test]
    fn read_only_library_rejects_edits() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let id = fx.img("lib/a.png", b"a");
        let glance = fx.dir("lib/.glance");
        let newer = r#"{"format":2,"uid":"u","items":{"a.png":{"t":1,"tags":["旧"]}},"extra":1}"#;
        fs::write(glance.join(store::FILE), newer).unwrap();
        let info = fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        assert_eq!(info.state, LibStateWire::ReadOnly);
        let r = fx.tag(&[id], &["新"]);
        assert_eq!((r.done, r.read_only, r.snapshot), (0, 1, None));
        assert_eq!(fx.tags_of(id), vec!["旧"]);
        fx.h.flush(SEC2);
        assert_eq!(fs::read_to_string(glance.join(store::FILE)).unwrap(), newer);
    }

    #[test]
    fn tag_rename_merges_and_renames_children() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let a = fx.img("lib/a.png", b"a");
        let b = fx.img("lib/b.png", b"b");
        fx.h.add(AddPath::Abs(lib)).unwrap();
        fx.tag(&[a], &["角色", "角色/女性"]);
        fx.tag(&[b], &["人物"]);
        let r = fx.h.tag_rename("角色".into(), "人物".into());
        assert_eq!(r.done, 1);
        assert!(r.skipped.is_empty());
        assert!(r.snapshot.is_some());
        assert_eq!(fx.tags_of(a), vec!["人物", "人物/女性"]);
        assert_eq!(fx.tags_of(b), vec!["人物"]);
        let names: Vec<String> = fx.h.tags(None).into_iter().map(|t| t.name).collect();
        assert!(!names.iter().any(|n| n.starts_with("角色")), "{names:?}");
        let tags = fx.h.tags(None);
        let parent = tags.iter().find(|t| t.name == "人物").unwrap();
        assert_eq!((parent.count, parent.depth), (2, 0));
        let child = tags.iter().find(|t| t.name == "人物/女性").unwrap();
        assert_eq!((child.count, child.depth), (1, 1));

        assert_eq!(fx.h.undo_annot(r.snapshot.unwrap()), Ok(1));
        assert_eq!(fx.tags_of(a), vec!["角色", "角色/女性"]);
    }

    #[test]
    fn tag_delete_removes_children() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let a = fx.img("lib/a.png", b"a");
        fx.h.add(AddPath::Abs(lib)).unwrap();
        fx.tag(&[a], &["角色", "角色/女性", "角色设计"]);
        let r = fx.h.tag_delete("角色".into());
        assert_eq!(r.done, 1);
        assert_eq!(fx.tags_of(a), vec!["角色设计"]);
    }

    #[test]
    fn tag_rename_skips_offline_libraries() {
        let fx = Fx::new();
        let l1 = fx.dir("lib1");
        let l2 = fx.dir("lib2");
        let a = fx.img("lib1/a.png", b"a");
        let b = fx.img("lib2/b.png", b"b");
        fx.h.add(AddPath::Abs(l1)).unwrap();
        fx.h.add(AddPath::Abs(l2.clone())).unwrap();
        fx.tag(&[a, b], &["角色"]);
        fx.h.flush(SEC2);
        fs::rename(&l2, fx.base.join("away")).unwrap();
        fx.h.poke();
        let r = fx.h.tag_rename("角色".into(), "人物".into());
        assert_eq!(r.done, 1);
        assert_eq!(r.skipped, vec!["lib2".to_string()]);
        assert_eq!(fx.tags_of(a), vec!["人物"]);
    }

    #[test]
    fn add_first_library_creates_inbox_and_becomes_default() {
        let fx = Fx::new();
        let l1 = fx.dir("lib1");
        let l2 = fx.dir("lib2");
        let i1 = fx.h.add(AddPath::Abs(l1.clone())).unwrap();
        assert!(i1.is_default);
        assert!(l1.join("收集箱").is_dir());
        let i2 = fx.h.add(AddPath::Abs(l2.clone())).unwrap();
        assert!(!i2.is_default);
        assert!(!l2.join("收集箱").exists());
        let list = crate::library::list::load(&fx.base.join("config"));
        assert_eq!(list.inbox, "收集箱");
        assert_eq!(list.libraries.len(), 2);

        fx.h.set_default(LibraryId(i2.id));
        assert!(l2.join("收集箱").is_dir());
        let infos = fx.h.list();
        assert!(!infos[0].is_default && infos[1].is_default);
    }

    #[test]
    fn set_inbox_persists_validates_and_does_not_touch_folders() {
        let fx = Fx::new();
        // 没登记过素材库时按界面语言给默认名。
        assert_eq!(fx.h.inbox(), "收集箱");
        let l1 = fx.dir("lib1");
        fx.h.add(AddPath::Abs(l1.clone())).unwrap();
        assert!(l1.join("收集箱").is_dir());

        for bad in ["", "  ", ".", "..", "a/b", "a\\b", "a:b"] {
            assert_eq!(
                fx.h.set_inbox(bad.into()),
                Err(LibError::InvalidName),
                "{bad:?}"
            );
        }
        assert_eq!(fx.h.inbox(), "收集箱");

        assert_eq!(
            fx.h.set_inbox("  参考 收件 ".into()),
            Ok("参考 收件".into())
        );
        assert_eq!(fx.h.inbox(), "参考 收件");
        let list = crate::library::list::load(&fx.base.join("config"));
        assert_eq!(list.inbox, "参考 收件");
        // 不改名旧文件夹，也不立刻建新文件夹。
        assert!(l1.join("收集箱").is_dir());
        assert!(!l1.join("参考 收件").exists());

        // 下次需要时（换默认素材库）按新名字建。
        let l2 = fx.dir("lib2");
        let i2 = fx.h.add(AddPath::Abs(l2.clone())).unwrap();
        fx.h.set_default(LibraryId(i2.id));
        assert!(l2.join("参考 收件").is_dir());
    }

    #[test]
    fn inbox_name_follows_language_when_unset() {
        let fx = Fx::with_lang(false);
        let l1 = fx.dir("lib1");
        fx.h.add(AddPath::Abs(l1.clone())).unwrap();
        assert!(l1.join("Inbox").is_dir());
    }

    #[test]
    fn add_rejects_nested_forbidden_and_duplicate() {
        let fx = Fx::new();
        let l1 = fx.dir("lib1");
        fx.h.add(AddPath::Abs(l1.clone())).unwrap();
        assert_eq!(
            fx.h.add(AddPath::Abs(l1.clone())),
            Err(LibError::AlreadyAdded)
        );
        assert!(matches!(
            fx.h.add(AddPath::Abs(fx.dir("lib1/sub"))),
            Err(LibError::Nested { .. })
        ));
        assert_eq!(
            fx.h.add(AddPath::Abs(fx.base.join("home"))),
            Err(LibError::Forbidden)
        );
        assert_eq!(
            fx.h.add(AddPath::Abs(fx.base.join("config"))),
            Err(LibError::Forbidden)
        );
        assert_eq!(
            fx.h.add(AddPath::Abs(fx.base.join("missing"))),
            Err(LibError::NotFound)
        );
    }

    #[test]
    fn remove_keeps_glance_dir_and_readd_via_snapshot() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let id = fx.img("lib/a.png", b"a");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        fx.tag(&[id], &["x"]);
        let lid = LibraryId(fx.h.list()[0].id);
        let n = fx.h.remove(lid).unwrap();
        assert!(fx.h.list().is_empty());
        assert!(fx.h.get(id).is_none());
        assert!(lib.join(".glance").join(store::FILE).is_file());
        assert_eq!(fx.items(&lib)["a.png"].tags, vec!["x"]);
        assert!(
            crate::library::list::load(&fx.base.join("config"))
                .libraries
                .is_empty()
        );

        assert!(fx.h.re_add(n));
        let infos = fx.h.list();
        assert_eq!(infos.len(), 1);
        assert!(infos[0].is_default);
        assert_eq!(fx.tags_of(id), vec!["x"]);
    }

    #[test]
    fn add_counts_images_in_background() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        fx.img("lib/a.png", b"a");
        fx.img("lib/b.jpg", b"b");
        fx.img("lib/sub/c.webp", b"c");
        fx.img("lib/notes.txt", b"t");
        fx.h.add(AddPath::Abs(lib)).unwrap();
        fx.h.flush(SEC2);
        assert_eq!(fx.h.list()[0].count, Some(3));
        let list = crate::library::list::load(&fx.base.join("config"));
        assert_eq!(list.libraries[0].count, Some(3));
    }

    #[test]
    fn fingerprints_are_filled_in_background() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let id = fx.img("lib/a.png", b"content");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        fx.tag(&[id], &["x"]);
        fx.h.flush(SEC2);
        let fp = fx.items(&lib)["a.png"].fp.expect("fp");
        assert_eq!(fp.size, 7);
        assert_eq!(
            Some(fp.b3),
            crate::library::recover::hash_file(&lib.join("a.png"))
        );
    }

    #[test]
    fn libraries_reload_after_restart() {
        let mut fx = Fx::new();
        let lib = fx.dir("lib");
        let id = fx.img("lib/a.png", b"a");
        fx.h.add(AddPath::Abs(lib)).unwrap();
        fx.tag(&[id], &["x"]);
        fx.restart();
        let infos = fx.h.list();
        assert_eq!(infos.len(), 1);
        assert_eq!(infos[0].state, LibStateWire::Ready);
        assert_eq!(fx.tags_of(id), vec!["x"]);
    }

    #[test]
    fn rating_and_note_edits() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let id = fx.img("lib/a.png", b"a");
        let outside = fx.img("other/b.png", b"b");
        fx.h.add(AddPath::Abs(lib)).unwrap();
        let r = fx.h.edit(vec![id, outside], EditOp::Rating(Some(4)));
        assert_eq!((r.done, r.not_in_library), (1, 1));
        assert_eq!(fx.h.edit(vec![id], EditOp::Rating(Some(9))).snapshot, None);
        fx.h.edit(vec![id], EditOp::Note("  冷蓝主光  ".into()));
        let a = fx.h.get(id).unwrap();
        assert_eq!(a.rating, Some(4));
        assert_eq!(a.note.as_deref(), Some("冷蓝主光"));
        assert!(fx.h.get(outside).is_none());
        fx.h.edit(vec![id], EditOp::Note("   ".into()));
        assert_eq!(fx.h.get(id).unwrap().note, None);
    }

    #[test]
    fn edits_in_session_emit_annots() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let id = fx.img("lib/a.png", b"a");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        fx.h.session_opened(5, lib, true, Vec::new());
        fx.tag(&[id], &["x"]);
        assert!(fx.events().contains(&LibraryEvent::Annots {
            generation: 5,
            items: vec![AnnotBrief {
                id: id.0,
                tags: vec!["x".into()],
                rating: None,
                has_note: false,
                has_source: false,
            }],
        }));
        let n = fx.h.edit(
            vec![id],
            EditOp::Tags {
                add: vec![],
                remove: vec!["X".into()],
            },
        );
        assert_eq!(n.done, 1);
        assert!(fx.events().contains(&LibraryEvent::AnnotsCleared {
            generation: 5,
            ids: vec![id.0],
        }));
        assert!(fx.events().contains(&LibraryEvent::Tags));
    }

    #[test]
    fn flush_writes_edits_before_slow_background_work() {
        use crate::library::state::Worker;
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let id = fx.img("lib/a.png", b"a");
        let mut w = Worker::new(
            fx.base.join("config2"),
            fx.base.join("home"),
            Vec::new(),
            fx.registry.clone(),
            true,
            Box::new(|_| {}),
        );
        w.load_all();
        w.add(lib.clone()).unwrap();
        w.edit(
            &[id],
            &EditOp::Tags {
                add: vec!["角色".into()],
                remove: vec![],
            },
        );
        assert!(w.has_fp_work());
        // 一个永远不回来的后台计数：旧实现要等到 3 秒期限才写盘。
        w.counting += 1;
        let t = std::thread::spawn(move || w.flush(Instant::now() + Duration::from_secs(3)));
        let main = lib.join(".glance").join(store::FILE);
        let start = Instant::now();
        let mut written = false;
        while start.elapsed() < Duration::from_secs(1) {
            if fs::read_to_string(&main).is_ok_and(|s| s.contains("角色")) {
                written = true;
                break;
            }
            std::thread::yield_now();
        }
        assert!(written, "标注应在等后台工作之前写出");
        t.join().unwrap();
    }

    #[test]
    fn undo_on_offline_library_is_an_error() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let id = fx.img("lib/a.png", b"a");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        let n = fx.tag(&[id], &["x"]).snapshot.unwrap();
        fx.h.flush(SEC2);
        fs::rename(&lib, fx.base.join("away")).unwrap();
        fx.h.poke();
        assert_eq!(fx.h.undo_annot(n), Err(()));
    }

    #[test]
    fn readd_refuses_when_it_would_nest() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        let n = fx.h.remove(LibraryId(fx.h.list()[0].id)).unwrap();
        fx.h.add(AddPath::Abs(fx.dir("lib/sub"))).unwrap();
        assert!(!fx.h.re_add(n));
        let infos = fx.h.list();
        assert_eq!(infos.len(), 1);
        assert_eq!(infos[0].name, "sub");
    }

    #[test]
    fn remove_refuses_when_unsaved_edits_cannot_be_written() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let id = fx.img("lib/a.png", b"a");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        fx.tag(&[id], &["x"]);
        fx.wait_counted();
        // 防抖还没到就把根目录挪走：改动写不出去。
        fs::rename(&lib, fx.base.join("away")).unwrap();
        let lid = LibraryId(fx.h.list()[0].id);
        assert_eq!(fx.h.remove(lid), None);
        assert_eq!(fx.h.list().len(), 1);
    }

    #[test]
    fn restored_from_backup_is_written_back_to_main_file() {
        let mut fx = Fx::new();
        let lib = fx.dir("lib");
        let id = fx.img("lib/a.png", b"a");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        fx.tag(&[id], &["备份"]);
        fx.h.flush(SEC2);
        fx.tag(&[id], &["主"]);
        fx.h.flush(SEC2);
        let glance = lib.join(".glance");
        assert!(glance.join("annotations.1.json").exists());
        fs::write(glance.join(store::FILE), "{ 坏了").unwrap();
        let restored = |fx: &Fx| {
            fx.events()
                .iter()
                .filter(|e| {
                    matches!(
                        e,
                        LibraryEvent::Notice {
                            code: NoticeCode::Restored,
                            ..
                        }
                    )
                })
                .count()
        };
        fx.restart();
        fx.h.list();
        assert_eq!(restored(&fx), 1);
        assert_eq!(fx.tags_of(id), vec!["备份"]);
        fx.restart();
        fx.h.list();
        assert_eq!(restored(&fx), 1, "恢复后应写回主文件，重启不再提示");
        assert_eq!(fx.items(&lib)["a.png"].tags, vec!["备份"]);
    }

    #[test]
    fn worker_keeps_serving_after_a_panic_and_writes_edits() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let id = fx.img("lib/a.png", b"a");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        fx.tag(&[id], &["甲"]);
        fx.h.send(Msg::Panic);
        // panic 之后尽力写出未写的改动，并继续处理命令。
        assert_eq!(fx.tags_of(id), vec!["甲"]);
        assert_eq!(fx.items(&lib)["a.png"].tags, vec!["甲"]);
        assert_eq!(fx.tag(&[id], &["乙"]).done, 1);
        fx.h.flush(SEC2);
        assert_eq!(fx.items(&lib)["a.png"].tags, vec!["甲", "乙"]);
    }

    #[test]
    fn unreadable_library_list_is_kept_not_overwritten() {
        let mut fx = Fx::new();
        // 等第一个工作线程读完清单（它会写出一份空清单），再把清单弄坏。
        fx.h.list();
        let cfg = fx.base.join("config");
        fs::create_dir_all(&cfg).unwrap();
        fs::write(cfg.join("libraries.json"), "{ 坏了").unwrap();
        fx.restart();
        assert!(fx.h.list().is_empty());
        let kept: Vec<String> = fs::read_dir(&cfg)
            .unwrap()
            .filter_map(|e| {
                let e = e.ok()?;
                let body = fs::read_to_string(e.path()).ok()?;
                (body == "{ 坏了").then(|| e.file_name().to_string_lossy().into_owned())
            })
            .collect();
        assert_eq!(kept.len(), 1, "读不出的清单应留底，不被空清单盖掉");
    }

    /// 补指纹时每个文件要算 `0` 这么久的替身磁盘（慢网盘、移动硬盘）。
    struct SlowDisk(Duration);

    use crate::library::follow::Disk;

    impl Disk for SlowDisk {
        fn stat(&self, p: &std::path::Path) -> Option<(u64, i64)> {
            crate::library::recover::RealDisk.stat(p)
        }
        fn hash(&self, p: &std::path::Path) -> Option<[u8; 16]> {
            std::thread::sleep(self.0);
            crate::library::recover::RealDisk.hash(p)
        }
    }

    /// 一个补指纹很慢的真实工作线程（自己的配置目录）。
    fn slow_handle(fx: &Fx, per_file: Duration) -> Handle {
        let mut w = crate::library::state::Worker::new(
            fx.base.join("config-slow"),
            fx.base.join("home"),
            Vec::new(),
            fx.registry.clone(),
            true,
            Box::new(|_| {}),
        );
        w.fp_disk = Box::new(SlowDisk(per_file));
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || run(w, rx));
        Handle {
            inner: Inner::Chan(tx),
        }
    }

    #[test]
    fn flush_and_commands_are_served_while_many_fingerprints_are_pending() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let ids: Vec<FileId> = (0..20)
            .map(|i| fx.img(&format!("lib/{i}.png"), format!("img{i}").as_bytes()))
            .collect();
        let h = slow_handle(&fx, Duration::from_millis(150));
        h.add(AddPath::Abs(lib.clone())).unwrap();
        // 20 个待补指纹，一共要 3 秒。
        h.edit(
            ids.clone(),
            EditOp::Tags {
                add: vec!["甲".into()],
                remove: vec![],
            },
        );
        let start = Instant::now();
        assert!(h.get(ids[0]).is_some());
        assert!(
            start.elapsed() < Duration::from_millis(600),
            "查询被补指纹卡住"
        );
        h.edit(vec![ids[0]], EditOp::Rating(Some(5)));
        assert!(
            start.elapsed() < Duration::from_millis(900),
            "改动被补指纹卡住"
        );
        // 退出时的 Flush：先写用户的改动（之后才在期限的一半内补指纹）。
        let fh = h.clone();
        let t = std::thread::spawn(move || fh.flush(SEC2));
        let main = lib.join(".glance").join(store::FILE);
        let sent = Instant::now();
        let mut written = false;
        while sent.elapsed() < Duration::from_millis(600) {
            let rated = fs::read(&main)
                .ok()
                .and_then(|b| store::parse(&b).ok())
                .is_some_and(|d| d.items.get("0.png").is_some_and(|r| r.rating == Some(5)));
            if rated {
                written = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(written, "退出写盘被补指纹卡住");
        t.join().unwrap();
        let items = store::parse(&fs::read(&main).unwrap()).unwrap().items;
        assert_eq!(items["19.png"].tags, vec!["甲"]);
    }

    #[test]
    fn pending_edits_are_written_before_a_long_fingerprint_starts() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let id = fx.img("lib/a.png", b"a");
        let h = slow_handle(&fx, Duration::from_secs(3));
        h.add(AddPath::Abs(lib.clone())).unwrap();
        h.edit(
            vec![id],
            EditOp::Tags {
                add: vec!["角色".into()],
                remove: vec![],
            },
        );
        let main = lib.join(".glance").join(store::FILE);
        let start = Instant::now();
        let mut written = false;
        while start.elapsed() < Duration::from_millis(800) {
            if fs::read_to_string(&main).is_ok_and(|s| s.contains("角色")) {
                written = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(written, "开始补一个很慢的指纹之前应先把改动写出");
    }

    fn hint(fx: &Fx, hints: Vec<FsHint>) {
        fx.h.hints(hints);
        // 请求与回信排在提示之后：回来时提示已处理完。
        fx.h.list();
    }

    #[test]
    fn session_opened_emits_rootlibs_then_annots() {
        let fx = Fx::new();
        let lib = fx.dir("parent/lib");
        let a = fx.img("parent/lib/sub/a.png", b"a");
        let info = fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        fx.tag(&[a], &["x"]);
        fx.events.lock().unwrap().clear();

        let a_path = lib.join("sub/a.png");
        fx.h.session_opened(7, lib.join("sub"), true, vec![(a.0, a_path.clone())]);
        fx.h.list();
        let ev = fx.events();
        let root_at = ev
            .iter()
            .position(|e| {
                *e == LibraryEvent::RootLibs {
                    generation: 7,
                    items: vec![RootLib {
                        id: info.id,
                        rel: String::new(),
                    }],
                    inbox: false,
                    inbox_rel: None,
                }
            })
            .expect("rootLibs");
        let full = LibraryEvent::Annots {
            generation: 7,
            items: vec![AnnotBrief {
                id: a.0,
                tags: vec!["x".into()],
                rating: None,
                has_note: false,
                has_source: false,
            }],
        };
        let annots_at = ev.iter().position(|e| *e == full).expect("annots");
        assert!(root_at < annots_at, "{ev:?}");

        // 打开库的上级：rel 是库所在的相对路径。
        fx.h.session_opened(8, fx.base.join("parent"), true, vec![(a.0, a_path.clone())]);
        fx.h.list();
        assert!(fx.events().contains(&LibraryEvent::RootLibs {
            generation: 8,
            items: vec![RootLib {
                id: info.id,
                rel: "lib".into(),
            }],
            inbox: false,
            inbox_rel: Some("lib/收集箱".into()),
        }));

        // 迟到的旧会话不覆盖新会话。
        fx.h.session_opened(6, lib.clone(), true, Vec::new());
        fx.h.list();
        assert!(
            !fx.events()
                .iter()
                .any(|e| matches!(e, LibraryEvent::RootLibs { generation: 6, .. }))
        );

        // 与素材库无关的目录：空的 rootLibs。
        fx.h.session_opened(9, fx.dir("elsewhere"), true, Vec::new());
        fx.h.list();
        assert!(fx.events().contains(&LibraryEvent::RootLibs {
            generation: 9,
            items: vec![],
            inbox: false,
            inbox_rel: None,
        }));
    }

    #[test]
    fn session_opened_virtual_emits_display_names_and_annots() {
        let fx = Fx::new();
        let la = fx.dir("a/参考图");
        let lb = fx.dir("b/参考图");
        let a = fx.img("a/参考图/x.png", b"a");
        let b = fx.img("b/参考图/y.png", b"b");
        let c = fx.img("b/参考图/z.png", b"c");
        let ia = fx.h.add(AddPath::Abs(la.clone())).unwrap();
        let ib = fx.h.add(AddPath::Abs(lb.clone())).unwrap();
        let libs = fx.h.session_libs();
        assert_eq!(
            libs.iter()
                .map(|l| (l.id, l.root.clone()))
                .collect::<Vec<_>>(),
            vec![
                (LibraryId(ia.id), la.clone()),
                (LibraryId(ib.id), lb.clone())
            ]
        );
        assert!(libs.iter().all(|l| !l.uid.is_empty()));
        fx.tag(&[a, b, c], &["x"]);
        fx.events.lock().unwrap().clear();

        let names = vec![
            (LibraryId(ia.id), "参考图".to_string()),
            (LibraryId(ib.id), "参考图 (2)".to_string()),
        ];
        fx.h.session_opened_virtual(
            11,
            names,
            vec![(a.0, la.join("x.png")), (b.0, lb.join("y.png"))],
        );
        fx.h.list();
        let ev = fx.events();
        let brief = |id: FileId| AnnotBrief {
            id: id.0,
            tags: vec!["x".into()],
            rating: None,
            has_note: false,
            has_source: false,
        };
        let root_at = ev
            .iter()
            .position(|e| {
                *e == LibraryEvent::RootLibs {
                    generation: 11,
                    items: vec![
                        RootLib {
                            id: ia.id,
                            rel: "参考图".into(),
                        },
                        RootLib {
                            id: ib.id,
                            rel: "参考图 (2)".into(),
                        },
                    ],
                    inbox: false,
                    inbox_rel: None,
                }
            })
            .expect("rootLibs");
        let annots_at = ev
            .iter()
            .position(|e| match e {
                LibraryEvent::Annots {
                    generation: 11,
                    items,
                } => {
                    let mut ids: Vec<u32> = items.iter().map(|i| i.id).collect();
                    ids.sort();
                    ids == vec![a.0, b.0] && items.contains(&brief(a))
                }
                _ => false,
            })
            .expect("只含这两张的全量 annots");
        assert!(root_at < annots_at, "{ev:?}");

        // 结果增量：补发新加入的那张。
        fx.events.lock().unwrap().clear();
        fx.h.annots_for(11, vec![(c.0, lb.join("z.png"))]);
        fx.h.list();
        assert!(fx.events().contains(&LibraryEvent::Annots {
            generation: 11,
            items: vec![brief(c)],
        }));
        // 旧会话的补发丢掉。
        fx.events.lock().unwrap().clear();
        fx.h.annots_for(10, vec![(c.0, lb.join("z.png"))]);
        fx.h.list();
        assert!(fx.events().is_empty(), "{:?}", fx.events());

        // 虚拟会话里改标注：照常发给前端；登记、移除素材库后的 rootLibs 仍是显示名。
        fx.events.lock().unwrap().clear();
        fx.tag(&[b], &["新"]);
        assert!(fx.events().iter().any(|e| matches!(
            e,
            LibraryEvent::Annots { generation: 11, items } if items.iter().any(|i| i.id == b.0)
        )));
        fx.h.add(AddPath::Abs(fx.dir("c/别的"))).unwrap();
        assert!(fx.events().iter().any(|e| matches!(
            e,
            LibraryEvent::RootLibs { generation: 11, items, .. } if items.len() == 2 && items[1].rel == "参考图 (2)"
        )));
    }

    fn last_inbox_flag(fx: &Fx, generation: u32) -> Option<bool> {
        fx.events().iter().rev().find_map(|e| match e {
            LibraryEvent::RootLibs {
                generation: g,
                inbox,
                ..
            } if *g == generation => Some(*inbox),
            _ => None,
        })
    }

    #[test]
    fn root_libs_marks_inbox_root() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        let inbox = lib.join(fx.h.inbox());
        fx.h.session_opened(1, inbox, true, Vec::new());
        fx.h.list();
        assert_eq!(last_inbox_flag(&fx, 1), Some(true));
        fx.h.session_opened(2, lib, true, Vec::new());
        fx.h.list();
        assert_eq!(last_inbox_flag(&fx, 2), Some(false));
    }

    fn last_inbox_rel(fx: &Fx, generation: u32) -> Option<Option<String>> {
        fx.events().iter().rev().find_map(|e| match e {
            LibraryEvent::RootLibs {
                generation: g,
                inbox_rel,
                ..
            } if *g == generation => Some(inbox_rel.clone()),
            _ => None,
        })
    }

    #[test]
    fn root_libs_reports_inbox_rel_when_inbox_under_root() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        let name = fx.h.inbox();
        fx.h.session_opened(1, lib.clone(), true, Vec::new());
        fx.h.list();
        assert_eq!(last_inbox_rel(&fx, 1), Some(Some(name.clone())));
        fx.h.session_opened(2, lib.join(&name), true, Vec::new());
        fx.h.list();
        assert_eq!(last_inbox_rel(&fx, 2), Some(Some(String::new())));
        fx.h.session_opened(3, fx.base.clone(), true, Vec::new());
        fx.h.list();
        assert_eq!(last_inbox_rel(&fx, 3), Some(Some(format!("lib/{name}"))));
        fx.h.session_opened(4, fx.dir("elsewhere"), true, Vec::new());
        fx.h.list();
        assert_eq!(last_inbox_rel(&fx, 4), Some(None));
    }

    #[test]
    fn guarded_dirs_are_library_roots_plus_default_inbox() {
        let fx = Fx::new();
        assert_eq!(fx.h.guarded_dirs(), Some(Vec::new()));
        let lib = fx.dir("lib");
        let lib2 = fx.dir("lib2");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        fx.h.add(AddPath::Abs(lib2.clone())).unwrap();
        let name = fx.h.inbox();
        let g = fx.h.guarded_dirs().unwrap();
        assert!(g.contains(&lib) && g.contains(&lib2));
        assert!(g.contains(&lib.join(&name)));
        assert!(!g.contains(&lib2.join(&name)), "只有默认库的收集箱");
    }

    #[test]
    fn virtual_and_other_library_roots_are_not_inbox() {
        let fx = Fx::new();
        let l1 = fx.dir("lib1");
        let i1 = fx.h.add(AddPath::Abs(l1)).unwrap();
        let l2 = fx.dir("lib2");
        fx.h.add(AddPath::Abs(l2.clone())).unwrap();
        let other = fx.dir(&format!("lib2/{}", fx.h.inbox()));
        fx.h.session_opened(1, other, true, Vec::new());
        fx.h.list();
        assert_eq!(last_inbox_flag(&fx, 1), Some(false));
        fx.h.session_opened_virtual(2, vec![(LibraryId(i1.id), "lib1".into())], Vec::new());
        fx.h.list();
        assert_eq!(last_inbox_flag(&fx, 2), Some(false));
    }

    #[test]
    fn set_default_and_set_inbox_reemit_root_libs() {
        let fx = Fx::new();
        let l1 = fx.dir("lib1");
        fx.h.add(AddPath::Abs(l1.clone())).unwrap();
        let l2 = fx.dir("lib2");
        let i2 = fx.h.add(AddPath::Abs(l2)).unwrap();
        let name = fx.h.inbox();
        fx.h.session_opened(1, l1.join(&name), true, Vec::new());
        fx.h.list();
        assert_eq!(last_inbox_flag(&fx, 1), Some(true));
        fx.h.set_inbox("别的名字".into()).unwrap();
        assert_eq!(last_inbox_flag(&fx, 1), Some(false));
        fx.h.set_inbox(name).unwrap();
        assert_eq!(last_inbox_flag(&fx, 1), Some(true));
        fx.h.set_default(LibraryId(i2.id));
        assert_eq!(last_inbox_flag(&fx, 1), Some(false));
    }

    #[test]
    fn add_and_remove_reemit_rootlibs() {
        let fx = Fx::new();
        let lib = fx.dir("top/lib");
        fx.h.session_opened(4, fx.base.join("top"), true, Vec::new());
        let info = fx.h.add(AddPath::Abs(lib)).unwrap();
        assert!(fx.events().contains(&LibraryEvent::RootLibs {
            generation: 4,
            items: vec![RootLib {
                id: info.id,
                rel: "lib".into(),
            }],
            inbox: false,
            inbox_rel: Some("lib/收集箱".into()),
        }));
        fx.events.lock().unwrap().clear();
        fx.h.remove(LibraryId(info.id)).unwrap();
        assert!(fx.events().contains(&LibraryEvent::RootLibs {
            generation: 4,
            items: vec![],
            inbox: false,
            inbox_rel: None,
        }));
    }

    #[test]
    fn session_opened_updates_count_only_when_whole_library_listed() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        fx.img("lib/a.png", b"a");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        fx.h.flush(SEC2);
        assert_eq!(fx.h.list()[0].count, Some(1));
        fx.img("lib/sub/b.png", b"b");
        let known = vec![(1, lib.join("a.png")), (2, lib.join("sub/b.png"))];
        // 不含子目录的打开只看到一部分：不改计数。
        fx.h.session_opened(1, lib.clone(), false, vec![known[0].clone()]);
        assert_eq!(fx.h.list()[0].count, Some(1));
        fx.h.session_opened(2, lib.clone(), true, known);
        assert_eq!(fx.h.list()[0].count, Some(2));
        let list = crate::library::list::load(&fx.base.join("config"));
        assert_eq!(list.libraries[0].count, Some(2));
    }

    #[test]
    fn session_opened_recovers_offline_library_present_again() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let a = fx.img("lib/a.png", b"a");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        fx.tag(&[a], &["x"]);
        fx.h.flush(SEC2);
        let away = fx.base.join("away");
        fs::rename(&lib, &away).unwrap();
        fx.h.poke();
        assert_eq!(fx.h.list()[0].state, LibStateWire::Offline);
        // 离线时打开别处：不核对（否则全部变离开项）。
        fx.h.session_opened(1, away.clone(), true, Vec::new());
        fs::rename(&away, &lib).unwrap();
        fx.h.session_opened(2, lib.clone(), true, vec![(a.0, lib.join("a.png"))]);
        assert_eq!(fx.h.list()[0].state, LibStateWire::Ready);
        assert_eq!(fx.tags_of(a), vec!["x"]);
    }

    #[test]
    fn hint_rename_moves_annotation() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let a = fx.img("lib/a.png", b"a");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        fx.tag(&[a], &["x"]);
        fx.h.session_opened(3, lib.clone(), true, vec![(a.0, lib.join("a.png"))]);
        fx.h.list();
        fs::rename(lib.join("a.png"), lib.join("b.png")).unwrap();
        hint(
            &fx,
            vec![FsHint::Renamed {
                from: lib.join("a.png"),
                to: lib.join("b.png"),
            }],
        );
        let b = fx.registry.register(&lib.join("b.png"));
        assert_eq!(fx.tags_of(b), vec!["x"]);
        assert!(fx.events().iter().any(|e| matches!(
            e,
            LibraryEvent::Annots { generation: 3, items } if items.iter().any(|i| i.id == b.0)
        )));
        fx.h.flush(SEC2);
        let items = fx.items(&lib);
        assert!(items["a.png"].is_clear());
        assert_eq!(items["b.png"].tags, vec!["x"]);
    }

    #[test]
    fn hint_dir_rename_moves_annotations_inside() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let a = fx.img("lib/d/a.png", b"a");
        let c = fx.img("lib/d/e/c.png", b"c");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        fx.tag(&[a], &["x"]);
        fx.tag(&[c], &["y"]);
        fs::rename(lib.join("d"), lib.join("n")).unwrap();
        hint(
            &fx,
            vec![FsHint::Renamed {
                from: lib.join("d"),
                to: lib.join("n"),
            }],
        );
        fx.h.flush(SEC2);
        let items = fx.items(&lib);
        assert_eq!(items["n/a.png"].tags, vec!["x"]);
        assert_eq!(items["n/e/c.png"].tags, vec!["y"]);
        assert!(!items["d/a.png"].is_live());
    }

    #[test]
    fn hint_touched_new_file_reattaches_by_content() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let a = fx.img("lib/a.png", b"content");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        fx.tag(&[a], &["x"]);
        fx.h.flush(SEC2); // 补出指纹
        fx.dir("outside");
        fs::rename(lib.join("a.png"), fx.base.join("outside/a.png")).unwrap();
        hint(&fx, vec![FsHint::Touched(lib.join("a.png"))]);
        fx.h.flush(SEC2);
        assert!(fx.items(&lib)["a.png"].gone.is_some());

        fs::rename(fx.base.join("outside/a.png"), lib.join("c.png")).unwrap();
        hint(&fx, vec![FsHint::Touched(lib.join("c.png"))]);
        let c = fx.registry.register(&lib.join("c.png"));
        assert_eq!(fx.tags_of(c), vec!["x"]);
    }

    #[test]
    fn hint_touched_changed_file_refreshes_fingerprint() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let a = fx.img("lib/a.png", b"old");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        fx.tag(&[a], &["x"]);
        fx.h.flush(SEC2);
        assert_eq!(fx.items(&lib)["a.png"].fp.unwrap().size, 3);
        fs::write(lib.join("a.png"), b"newer content").unwrap();
        hint(&fx, vec![FsHint::Touched(lib.join("a.png"))]);
        fx.h.flush(SEC2);
        let r = &fx.items(&lib)["a.png"];
        assert_eq!(r.tags, vec!["x"]);
        assert_eq!(r.fp.unwrap().size, 13);
    }

    #[test]
    fn hint_listed_dir_marks_missing_gone() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let a = fx.img("lib/d/a.png", b"a");
        let b = fx.img("lib/d/b.png", b"b");
        let c = fx.img("lib/d/e/c.png", b"c");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        fx.tag(&[a, b, c], &["x"]);
        fs::remove_file(lib.join("d/a.png")).unwrap();
        fs::remove_file(lib.join("d/e/c.png")).unwrap();
        hint(&fx, vec![FsHint::Listed(lib.join("d"))]);
        fx.h.flush(SEC2);
        let items = fx.items(&lib);
        assert!(items["d/a.png"].gone.is_some());
        assert!(items["d/b.png"].is_live());
        // 只看直接一层。
        assert!(items["d/e/c.png"].is_live());

        // 整个目录被删：Touched(目录) 把下面的都变离开项。
        fs::remove_dir_all(lib.join("d")).unwrap();
        hint(&fx, vec![FsHint::Touched(lib.join("d"))]);
        fx.h.flush(SEC2);
        let items = fx.items(&lib);
        assert!(items["d/b.png"].gone.is_some());
        assert!(items["d/e/c.png"].gone.is_some());
    }

    #[test]
    fn hint_ignores_non_images_and_paths_outside_libraries() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let a = fx.img("lib/a.png", b"same");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        fx.tag(&[a], &["x"]);
        fx.h.flush(SEC2);
        fs::remove_file(lib.join("a.png")).unwrap();
        hint(&fx, vec![FsHint::Touched(lib.join("a.png"))]);
        // 内容相同的非图片文件不认回。
        fs::write(lib.join("same.txt"), b"same").unwrap();
        let other = fx.img("other/a.png", b"same");
        hint(
            &fx,
            vec![
                FsHint::Touched(lib.join("same.txt")),
                FsHint::Touched(fx.base.join("other/a.png")),
            ],
        );
        assert!(fx.h.get(other).is_none());
        fx.h.flush(SEC2);
        let items = fx.items(&lib);
        assert!(items["a.png"].gone.is_some());
        assert!(!items.contains_key("same.txt"));
    }

    /// 父目录会话里一个带指纹的标注；返回 (库根, 图的 id)。
    fn parent_session_lib(fx: &Fx) -> (PathBuf, FileId) {
        let lib = fx.dir("p/lib");
        let a = fx.img("p/lib/d/a.png", b"content");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        fx.tag(&[a], &["x"]);
        fx.h.flush(SEC2);
        fx.h.session_opened(1, fx.base.join("p"), true, vec![(a.0, lib.join("d/a.png"))]);
        (lib, a)
    }

    fn assert_restored(fx: &Fx, lib: &std::path::Path, a: FileId) {
        fx.h.poke();
        assert_eq!(fx.h.list()[0].state, LibStateWire::Ready);
        assert_eq!(fx.tags_of(a), vec!["x"]);
        fx.h.flush(SEC2);
        let r = &fx.items(lib)["d/a.png"];
        assert!(r.is_live(), "{r:?}");
        assert_eq!(r.tags, vec!["x"]);
    }

    #[test]
    fn hint_root_deleted_under_parent_goes_offline_not_gone() {
        let fx = Fx::new();
        let (lib, a) = parent_session_lib(&fx);
        let away = fx.base.join("trash-lib");
        fs::rename(&lib, &away).unwrap();
        hint(
            &fx,
            vec![
                FsHint::Touched(lib.clone()),
                FsHint::Touched(lib.join("d/a.png")),
                FsHint::Listed(fx.base.join("p")),
            ],
        );
        assert_eq!(fx.h.list()[0].state, LibStateWire::Offline);
        assert!(fx.events().iter().any(|e| matches!(
            e,
            LibraryEvent::Libraries { items }
                if items.first().is_some_and(|l| l.state == LibStateWire::Offline)
        )));
        fs::rename(&away, &lib).unwrap();
        assert_restored(&fx, &lib, a);
    }

    #[test]
    fn hint_root_renamed_under_parent_goes_offline_not_gone() {
        let fx = Fx::new();
        let (lib, a) = parent_session_lib(&fx);
        let lib2 = fx.base.join("p/lib2");
        fs::rename(&lib, &lib2).unwrap();
        hint(
            &fx,
            vec![FsHint::Renamed {
                from: lib.clone(),
                to: lib2.clone(),
            }],
        );
        assert_eq!(fx.h.list()[0].state, LibStateWire::Offline);
        fs::rename(&lib2, &lib).unwrap();
        assert_restored(&fx, &lib, a);
    }

    #[test]
    fn hint_touched_dir_dragged_in_reattaches_by_content() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let a = fx.img("lib/a.png", b"content");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        fx.tag(&[a], &["x"]);
        fx.h.flush(SEC2);
        fx.dir("outside/d");
        fs::rename(lib.join("a.png"), fx.base.join("outside/d/a.png")).unwrap();
        hint(&fx, vec![FsHint::Touched(lib.join("a.png"))]);
        fs::rename(fx.base.join("outside/d"), lib.join("d")).unwrap();
        // 改名只报了一半：只有新目录的 Touched。
        hint(&fx, vec![FsHint::Touched(lib.join("d"))]);
        let moved = fx.registry.register(&lib.join("d/a.png"));
        assert_eq!(fx.tags_of(moved), vec!["x"]);
    }

    #[test]
    fn hint_safe_save_over_annotated_file_refreshes_fingerprint() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let a = fx.img("lib/a.png", b"old");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        fx.tag(&[a], &["x"]);
        fx.h.flush(SEC2);
        fs::write(lib.join(".a.png.tmp"), b"saved by an editor").unwrap();
        fs::rename(lib.join(".a.png.tmp"), lib.join("a.png")).unwrap();
        hint(
            &fx,
            vec![FsHint::Renamed {
                from: lib.join(".a.png.tmp"),
                to: lib.join("a.png"),
            }],
        );
        fx.h.flush(SEC2);
        let r = &fx.items(&lib)["a.png"];
        assert_eq!(r.tags, vec!["x"]);
        assert_eq!(r.fp.unwrap().size, 18);
    }

    #[cfg(unix)]
    #[test]
    fn hint_unreadable_path_is_not_treated_as_missing() {
        use std::os::unix::fs::PermissionsExt;
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let a = fx.img("lib/locked/a.png", b"a");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        fx.tag(&[a], &["x"]);
        let locked = lib.join("locked");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        let denied = fs::metadata(locked.join("a.png")).is_err();
        hint(&fx, vec![FsHint::Touched(locked.join("a.png"))]);
        let tags = fx.tags_of(a);
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        if denied {
            assert_eq!(tags, vec!["x"]);
        }
    }

    #[test]
    fn notify_moves_annotation() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let a = fx.img("lib/a.png", b"a");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        fx.tag(&[a], &["x"]);
        fs::rename(lib.join("a.png"), lib.join("b.png")).unwrap();
        fx.h.notify(vec![Change::Moved {
            from: lib.join("a.png"),
            to: lib.join("b.png"),
        }]);
        let b = fx.registry.register(&lib.join("b.png"));
        assert_eq!(fx.tags_of(b), vec!["x"]);
    }

    // ---------- 镜像：素材库线程发给索引线程的内容 ----------

    use crate::search::mirror::Mirror;

    /// 先 `get` 一次让工作线程把之前的消息都处理完，再取走记录。
    fn sent_mirrors(fx: &Fx) -> Vec<Mirror> {
        fx.h.list();
        fx.captured.mirrors()
    }

    #[test]
    fn mirror_add_tag_sends_delta_with_new_tag() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let id = fx.img("lib/a.png", b"a");
        fx.h.add(AddPath::Abs(lib)).unwrap();
        fx.tag(&[id], &["角色"]);
        let ms = sent_mirrors(&fx);
        let hit = ms.iter().any(|m| {
            matches!(m, Mirror::Delta { upserts, removes, .. }
                if removes.is_empty()
                    && upserts.iter().any(|(k, a)| k == "a.png" && a.tags == vec!["角色".to_string()]))
        });
        assert!(hit, "{ms:?}");
    }

    #[test]
    fn mirror_loaded_library_sends_full_lib() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let id = fx.img("lib/a.png", b"a");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        fx.tag(&[id], &["x"]);
        let mut fx = fx;
        fx.restart();
        let ms = sent_mirrors(&fx);
        let last_lib = ms.iter().rev().find_map(|m| match m {
            Mirror::Lib { items, root, .. } => Some((items.clone(), root.clone())),
            _ => None,
        });
        let (items, root) = last_lib.expect("全量镜像");
        assert_eq!(root, lib);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].0, "a.png");
        assert_eq!(items[0].1.tags, vec!["x".to_string()]);
    }

    #[test]
    fn mirror_follow_move_removes_old_key_and_adds_new() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let a = fx.img("lib/a.png", b"a");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        fx.tag(&[a], &["x"]);
        fs::rename(lib.join("a.png"), lib.join("b.png")).unwrap();
        fx.h.notify(vec![Change::Moved {
            from: lib.join("a.png"),
            to: lib.join("b.png"),
        }]);
        let ms = sent_mirrors(&fx);
        let (mut removed_old, mut added_new) = (false, false);
        for m in &ms {
            if let Mirror::Delta {
                upserts, removes, ..
            } = m
            {
                removed_old |= removes.iter().any(|k| k == "a.png");
                added_new |= upserts
                    .iter()
                    .any(|(k, a)| k == "b.png" && a.tags == vec!["x".to_string()]);
            }
        }
        assert!(removed_old && added_new, "{ms:?}");
    }

    #[test]
    fn mirror_clearing_a_tag_removes_the_key() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let id = fx.img("lib/a.png", b"a");
        fx.h.add(AddPath::Abs(lib)).unwrap();
        fx.tag(&[id], &["x"]);
        fx.h.edit(
            vec![id],
            EditOp::Tags {
                add: vec![],
                remove: vec!["x".into()],
            },
        );
        let ms = sent_mirrors(&fx);
        let last = ms.iter().rev().find_map(|m| match m {
            Mirror::Delta { removes, .. } if !removes.is_empty() => Some(removes.clone()),
            _ => None,
        });
        assert_eq!(last, Some(vec!["a.png".to_string()]), "{ms:?}");
    }

    #[test]
    fn mirror_remove_library_sends_gone_and_drops_it_from_list() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let info = fx.h.add(AddPath::Abs(lib)).unwrap();
        let uid = fx.captured.libraries().last().unwrap()[0].uid.clone();
        fx.h.remove(LibraryId(info.id)).unwrap();
        let sent = {
            fx.h.list();
            fx.captured.sent()
        };
        let gone = sent
            .iter()
            .position(|s| {
                *s == crate::search::worker::Sent::Mirror(Mirror::LibGone { uid: uid.clone() })
            })
            .expect("LibGone");
        let empty = sent
            .iter()
            .rposition(|s| matches!(s, crate::search::worker::Sent::Libraries(l) if l.is_empty()))
            .expect("清单里不再有它");
        let _ = (empty, gone); // 两者顺序不限，索引线程都能处理
    }

    #[test]
    fn mirror_offline_library_is_listed_as_offline() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        assert!(fx.captured.libraries().last().unwrap()[0].online);
        fx.wait_counted();
        fs::rename(&lib, fx.base.join("away")).unwrap();
        fx.h.poke();
        fx.h.list();
        let last = fx.captured.libraries().pop().unwrap();
        assert_eq!(last.len(), 1);
        assert!(!last[0].online);
    }
}
