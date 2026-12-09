//! 工作线程内部的状态：素材库的加载、写盘、外部检查、登记与事件（设计 6.1、8.2）。
//! 标注改动与撤销在 `annot.rs`，登记与移除在 `register.rs`。

use super::follow::{self, Change, Disk, Lib};
use super::list::{self, InboxCard, ListEntry, ListFile};
use super::model::{Items, LibraryId, Record};
use super::paths::{self, Forbidden};
use super::recover::{self, FileInfo, RealDisk};
use super::store::{self, Doc, FileStamp, Loaded};
use super::types::*;
use crate::catalog::registry::{FileId, Registry};
use crate::fileops::undo::UndoLog;
use crate::search::mirror::{AnnotLite, Mirror};
use crate::search::worker::LibRoot;
use crate::state::session::SessionStore;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

const DEBOUNCE: Duration = Duration::from_millis(1000);
const CHECK_EVERY: Duration = Duration::from_secs(60);
pub(super) const SNAPSHOTS: usize = 4;
pub(crate) const GLANCE_DIR: &str = ".glance";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LibState {
    Loading,
    Ready,
    Offline,
    ReadOnly,
}

pub(super) struct Meta {
    pub uid: String,
    pub state: LibState,
    /// 上次读到或写出的主文件长度与修改时间。
    pub stamp: Option<FileStamp>,
    pub dirty: bool,
    /// 有未写出的标注改动（不只是补出来的指纹）：开始补指纹前要先写出。
    pub edited: bool,
    pub changed_at: Instant,
    /// 写失败已提示过，成功前不再重复提示。
    pub write_failed: bool,
    pub count: Option<u64>,
    pub thumbs: Vec<String>,
    /// 已应用到内存、等下次写盘成功后才删的待登记记录文件。
    pub collect_pending: Vec<PathBuf>,
}

impl Meta {
    fn new(uid: String, count: Option<u64>) -> Self {
        Meta {
            uid,
            state: LibState::Loading,
            stamp: None,
            dirty: false,
            edited: false,
            changed_at: Instant::now(),
            write_failed: false,
            count,
            thumbs: Vec::new(),
            collect_pending: Vec::new(),
        }
    }
}

pub(super) struct Removed {
    pub entry: ListEntry,
    pub was_default: bool,
}

pub(super) struct Snap {
    pub n: u64,
    pub records: Vec<(LibraryId, String, Option<Record>)>,
    pub removed: Option<Removed>,
}

pub struct Worker {
    pub(super) config_dir: PathBuf,
    pub(super) home: PathBuf,
    pub(super) extra: Vec<PathBuf>,
    pub(super) forbidden: Option<Forbidden>,
    pub(super) registry: Arc<Registry>,
    pub(super) emit: super::worker::Emit,
    pub(super) lang_is_zh: bool,
    pub(super) list: ListFile,
    pub(super) libs: Vec<Lib>,
    pub(super) meta: Vec<Meta>,
    pub(super) next_id: u32,
    pub(super) snaps: VecDeque<Snap>,
    pub(super) next_snap: u64,
    pub(super) session: Option<(u32, PathBuf)>,
    /// 当前会话是否包含子目录（不含时只有根目录直接一层算在会话里）。
    pub(super) session_recursive: bool,
    /// 当前会话是搜索会话时：（库编号，显示名）。这时 `session` 的根是空路径。
    pub(super) session_virtual: Option<Vec<(LibraryId, String)>>,
    pub(super) fp_queue: VecDeque<(LibraryId, String)>,
    pub(super) fp_set: HashSet<(LibraryId, String)>,
    pub(super) count_tx: Sender<(LibraryId, u64)>,
    pub(super) count_rx: Receiver<(LibraryId, u64)>,
    pub(super) counting: usize,
    pub(super) last_check: Instant,
    /// 补指纹用的磁盘（测试换成慢的替身）。
    pub(super) fp_disk: Box<dyn Disk + Send>,
    /// 清单文件读不出、也没能改名留底：这次运行不写它，免得盖掉。
    pub(super) list_frozen: bool,
    /// 已应用、待删的待登记记录文件：同一份再送来时不再应用。
    pub(super) applied: HashSet<PathBuf>,
    /// 写盘后删不掉的待登记记录文件：这次运行里不再应用（免得把用户去掉的标签加回来）。
    pub(super) stuck: HashSet<PathBuf>,
    /// 已为之记过日志的、在素材库里但键不合规的记录文件（只记一次）。
    pub(super) warned: HashSet<PathBuf>,
    /// 与文件操作共用的撤销日志：运行中收到的图记一步 `Collect`。
    pub(super) undo: UndoLog,
    /// `session.json` 的唯一写入方：收集箱计数存在这里。
    pub(super) session_store: Arc<SessionStore>,
    /// 本次启动的时刻（由 `Handle::start` 给，与收件监听用同一个值）：
    /// 定时重扫队列时，`ms` 不早于它的记录算运行中新到的。
    pub(super) started_ms: i64,
    /// 这次运行里已经记过撤销的队列文件：同一份再应用时不再记。
    pub(super) undo_recorded: HashSet<PathBuf>,
    /// 待删的 `new` 记录文件 → 它的图片路径；删掉记录时才算进收集箱计数。
    pub(super) pending_new: HashMap<PathBuf, PathBuf>,
    /// 搜索索引线程的入口：标注镜像与库清单发给它（没有时不发）。
    pub(super) search: Option<crate::search::Handle>,
    /// 上一次发给索引线程的库清单：没变就不重复发。
    pub(super) sent_libs: Option<Vec<LibRoot>>,
}

/// 搜索用到的标注字段。
fn lite(r: &Record) -> AnnotLite {
    AnnotLite {
        tags: r.tags.clone(),
        rating: r.rating,
        note: r.note.clone(),
        source_title: r.source.as_ref().map(|s| s.title.clone()),
        source_page: r.source.as_ref().map(|s| s.page.clone()),
        source_image: r.source.as_ref().map(|s| s.image.clone()),
        collected_ms: r.source.as_ref().map(|s| s.collected_ms),
    }
}

pub(super) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// 键按 `/` 拆成路径组件接到根上（Windows 上也得到原生分隔符）。
pub(super) fn key_path(root: &Path, key: &str) -> PathBuf {
    let mut p = root.to_path_buf();
    for seg in key.split('/') {
        p.push(seg);
    }
    p
}

pub(crate) fn lib_name(root: &Path) -> String {
    root.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| root.to_string_lossy().into_owned())
}

/// 列出素材库里的图片（只列名字、大小与修改时间）。
fn list_files(root: &Path) -> Vec<FileInfo> {
    let mut out = Vec::new();
    crate::catalog::scan::scan(root, true, &AtomicBool::new(false), &mut |batch| {
        for e in batch {
            let Ok(rel) = e.path.strip_prefix(root) else {
                continue;
            };
            let rel: Vec<String> = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            let rel = rel.join("/");
            if !store::valid_key(&rel) {
                continue;
            }
            out.push(FileInfo {
                rel,
                size: e.size,
                mtime_ms: e.mtime_ms,
            });
        }
    });
    out
}

/// 两份 `items` 里内容不同的键。
pub(super) fn diff_keys(id: LibraryId, before: &Items, after: &Items) -> Vec<(LibraryId, String)> {
    let mut keys: Vec<&String> = before.keys().chain(after.keys()).collect();
    keys.sort();
    keys.dedup();
    keys.into_iter()
        .filter(|k| before.get(*k) != after.get(*k))
        .map(|k| (id, k.clone()))
        .collect()
}

impl Worker {
    pub fn new(
        config_dir: PathBuf,
        home: PathBuf,
        extra: Vec<PathBuf>,
        registry: Arc<Registry>,
        lang_is_zh: bool,
        emit: super::worker::Emit,
    ) -> Self {
        let (count_tx, count_rx) = mpsc::channel();
        Worker {
            config_dir,
            home,
            extra,
            forbidden: None,
            registry,
            emit,
            lang_is_zh,
            list: ListFile::default(),
            libs: Vec::new(),
            meta: Vec::new(),
            next_id: 0,
            snaps: VecDeque::new(),
            next_snap: 0,
            session: None,
            session_recursive: true,
            session_virtual: None,
            fp_queue: VecDeque::new(),
            fp_set: HashSet::new(),
            count_tx,
            count_rx,
            counting: 0,
            last_check: Instant::now(),
            fp_disk: Box::new(RealDisk),
            list_frozen: false,
            applied: HashSet::new(),
            stuck: HashSet::new(),
            warned: HashSet::new(),
            undo: UndoLog::default(),
            session_store: Arc::new(SessionStore::memory()),
            // 没给启动时刻时（只在测试里直接构造）全部算积压。
            started_ms: i64::MAX,
            undo_recorded: HashSet::new(),
            pending_new: HashMap::new(),
            search: None,
            sent_libs: None,
        }
    }

    // ---------- 基础 ----------

    pub(super) fn idx(&self, id: LibraryId) -> Option<usize> {
        self.libs.iter().position(|l| l.id == id)
    }

    pub(super) fn set_state(&mut self, i: usize, s: LibState) {
        self.meta[i].state = s;
        self.libs[i].writable = s == LibState::Ready;
    }

    pub(super) fn emit(&self, ev: LibraryEvent) {
        (self.emit)(ev);
    }

    pub(super) fn notice(&self, code: NoticeCode, i: usize) {
        self.emit(LibraryEvent::Notice {
            code,
            library: self.libs[i].id.0,
        });
    }

    pub(super) fn info(&self, i: usize) -> LibraryInfo {
        let m = &self.meta[i];
        LibraryInfo {
            id: self.libs[i].id.0,
            name: lib_name(&self.libs[i].root),
            path: self.libs[i].root.to_string_lossy().into_owned(),
            count: m.count,
            state: match m.state {
                LibState::Loading => LibStateWire::Loading,
                LibState::Ready => LibStateWire::Ready,
                LibState::Offline => LibStateWire::Offline,
                LibState::ReadOnly => LibStateWire::ReadOnly,
            },
            is_default: self.is_default_uid(&m.uid),
            thumbs: m.thumbs.clone(),
            inbox: self.is_default_uid(&m.uid).then(|| {
                let name = self.inbox();
                let card = self.inbox_card();
                InboxInfo {
                    path: self.libs[i].root.join(&name).to_string_lossy().into_owned(),
                    count: card.and_then(|c| c.count),
                    thumbs: card.map(|c| c.thumbs.clone()).unwrap_or_default(),
                }
            }),
        }
    }

    fn is_default_uid(&self, uid: &str) -> bool {
        self.list.default.as_deref() == Some(uid)
    }

    /// 首页收集箱行记下的张数与缩略图：默认库或收集箱名换过就作废。
    pub(super) fn inbox_card(&self) -> Option<&InboxCard> {
        let card = self.list.inbox_card.as_ref()?;
        (self.list.default.as_deref() == Some(card.uid.as_str()) && card.name == self.inbox())
            .then_some(card)
    }

    pub fn infos(&self) -> Vec<LibraryInfo> {
        (0..self.libs.len()).map(|i| self.info(i)).collect()
    }

    pub(super) fn emit_libraries(&mut self) {
        self.emit(LibraryEvent::Libraries {
            items: self.infos(),
        });
        self.send_lib_roots();
    }

    /// 全量的库清单发给索引线程（离线的 `online: false`）；与上次相同就不发。
    fn send_lib_roots(&mut self) {
        let Some(search) = &self.search else { return };
        let roots: Vec<LibRoot> = (0..self.libs.len())
            .map(|i| LibRoot {
                id: self.libs[i].id.0,
                uid: self.meta[i].uid.clone(),
                root: self.libs[i].root.clone(),
                online: self.meta[i].state != LibState::Offline,
            })
            .collect();
        if self.sent_libs.as_ref() == Some(&roots) {
            return;
        }
        self.sent_libs = Some(roots.clone());
        search.libraries(roots);
    }

    /// 这些键现在的内容作为增量发给索引线程：活记录是 upsert，其余（含离开项）是 remove。
    pub(super) fn mirror_keys(&self, keys: &[(LibraryId, String)]) {
        let Some(search) = &self.search else { return };
        type Part = (usize, Vec<(String, AnnotLite)>, Vec<String>);
        let mut by_lib: Vec<Part> = Vec::new();
        for (id, key) in keys {
            let Some(i) = self.idx(*id) else { continue };
            let n = match by_lib.iter().position(|(l, _, _)| *l == i) {
                Some(n) => n,
                None => {
                    by_lib.push((i, Vec::new(), Vec::new()));
                    by_lib.len() - 1
                }
            };
            match self.libs[i].items.get(key).filter(|r| r.is_live()) {
                Some(r) => by_lib[n].1.push((key.clone(), lite(r))),
                None => by_lib[n].2.push(key.clone()),
            }
        }
        for (i, upserts, removes) in by_lib {
            search.mirror(Mirror::Delta {
                uid: self.meta[i].uid.clone(),
                upserts,
                removes,
            });
        }
    }

    /// 一个库的全部活记录，整份发给索引线程。
    pub(super) fn mirror_lib(&self, i: usize) {
        let Some(search) = &self.search else { return };
        let items = self.libs[i]
            .items
            .iter()
            .filter(|(_, r)| r.is_live())
            .map(|(k, r)| (k.clone(), lite(r)))
            .collect();
        search.mirror(Mirror::Lib {
            uid: self.meta[i].uid.clone(),
            root: self.libs[i].root.clone(),
            items,
        });
    }

    pub(super) fn save_list(&mut self) {
        if self.list_frozen {
            return;
        }
        self.list.libraries = self
            .libs
            .iter()
            .zip(&self.meta)
            .map(|(l, m)| ListEntry {
                path: l.root.to_string_lossy().into_owned(),
                uid: m.uid.clone(),
                count: m.count,
                thumbs: m.thumbs.clone(),
            })
            .collect();
        let _ = list::save(&self.config_dir, &self.list);
    }

    pub(super) fn forbidden(&mut self) -> &Forbidden {
        if self.forbidden.is_none() {
            // 规范化要碰磁盘，所以放到工作线程里第一次用时做。
            let n = |p: &Path| paths::norm(p).unwrap_or_else(|_| p.to_path_buf());
            let extra: Vec<PathBuf> = self.extra.iter().map(|p| n(p)).collect();
            self.forbidden = Some(paths::forbidden(&n(&self.home), &extra));
        }
        self.forbidden.as_ref().expect("set above")
    }

    /// 改动过的键：标脏、通知前端；`tags` 为真时另发 `tags`。
    pub(super) fn touched(&mut self, keys: &[(LibraryId, String)], tags: bool) {
        if keys.is_empty() {
            return;
        }
        let now = Instant::now();
        for (id, _) in keys {
            if let Some(i) = self.idx(*id) {
                self.meta[i].dirty = true;
                self.meta[i].edited = true;
                self.meta[i].changed_at = now;
            }
        }
        self.queue_fps(keys);
        self.mirror_keys(keys);
        self.emit_annots(keys);
        if tags {
            self.emit(LibraryEvent::Tags);
        }
    }

    /// 只对当前会话里的图发 `annots` / `annotsCleared`。
    pub(super) fn emit_annots(&self, keys: &[(LibraryId, String)]) {
        let Some((generation, root)) = &self.session else {
            return;
        };
        let mut items = Vec::new();
        let mut cleared = Vec::new();
        for (id, key) in keys {
            let Some(i) = self.idx(*id) else { continue };
            let path = key_path(&self.libs[i].root, key);
            if !self.session_has(root, &path) {
                continue;
            }
            match self.libs[i].items.get(key).filter(|r| r.is_live()) {
                Some(r) => items.push(AnnotBrief {
                    id: self.registry.register(&path).0,
                    tags: r.tags.clone(),
                    rating: r.rating,
                    has_note: r.note.is_some(),
                    has_source: r.source.is_some(),
                }),
                // 没有活记录：只为磁盘上还在的文件发，免得为已不存在的路径登记新 id。
                None if path.exists() => cleared.push(self.registry.register(&path).0),
                None => {}
            }
        }
        if !items.is_empty() {
            self.emit(LibraryEvent::Annots {
                generation: *generation,
                items,
            });
        }
        if !cleared.is_empty() {
            self.emit(LibraryEvent::AnnotsCleared {
                generation: *generation,
                ids: cleared,
            });
        }
    }

    // ---------- 指纹与计数 ----------

    pub(super) fn queue_fps(&mut self, keys: &[(LibraryId, String)]) {
        for (id, key) in keys {
            let Some(i) = self.idx(*id) else { continue };
            let needs = self.libs[i]
                .items
                .get(key)
                .is_some_and(|r| r.is_live() && r.fp.is_none());
            if needs {
                self.queue_fp(*id, key.clone());
            }
        }
    }

    pub(super) fn queue_fp(&mut self, id: LibraryId, key: String) {
        if self.fp_set.insert((id, key.clone())) {
            self.fp_queue.push_back((id, key));
        }
    }

    pub fn has_fp_work(&self) -> bool {
        !self.fp_queue.is_empty()
    }

    /// 有能写出的标注改动还没写（写失败过的不算，免得每补一个指纹都重试一次）。
    pub fn has_unsaved_edits(&self) -> bool {
        self.meta
            .iter()
            .any(|m| m.edited && m.state == LibState::Ready && !m.write_failed)
    }

    /// 补算至多 `n` 个指纹。只改 `fp`，不动 `t`（不是用户的改动，合并时不该盖过别人）。
    pub fn fill_fps(&mut self, n: usize) {
        for _ in 0..n {
            let Some((id, key)) = self.fp_queue.pop_front() else {
                return;
            };
            self.fp_set.remove(&(id, key.clone()));
            let Some(i) = self.idx(id) else { continue };
            if self.meta[i].state != LibState::Ready {
                continue;
            }
            let path = key_path(&self.libs[i].root, &key);
            let Some(rec) = self.libs[i].items.get(&key).filter(|r| r.is_live()) else {
                continue;
            };
            let Some((size, mtime)) = self.fp_disk.stat(&path) else {
                continue;
            };
            if rec
                .fp
                .is_some_and(|f| f.size == size && f.mtime_ms == mtime)
            {
                continue;
            }
            if let Some(fp) = recover::fingerprint(self.fp_disk.as_ref(), &path)
                && let Some(r) = self.libs[i].items.get_mut(&key)
            {
                r.fp = Some(fp);
                self.meta[i].dirty = true;
            }
        }
    }

    pub(super) fn spawn_count(&mut self, i: usize) {
        let root = self.libs[i].root.clone();
        let id = self.libs[i].id;
        let tx = self.count_tx.clone();
        let spawned = std::thread::Builder::new()
            .name("glance-library-count".into())
            .spawn(move || {
                let n =
                    crate::catalog::scan::scan(&root, true, &AtomicBool::new(false), &mut |_| {});
                let _ = tx.send((id, n as u64));
            });
        if spawned.is_ok() {
            self.counting += 1;
        }
    }

    pub(super) fn apply_count(&mut self, id: LibraryId, n: u64) {
        self.counting = self.counting.saturating_sub(1);
        if let Some(i) = self.idx(id) {
            self.meta[i].count = Some(n);
            self.save_list();
            self.emit_libraries();
        }
    }

    /// 前端打开 `root` 时汇报的前几张缩略图键与张数：`root` 恰是某个库的根时记下缩略图，
    /// 是默认库的收集箱时记下缩略图与张数（首页收集箱行），其余忽略。
    pub(super) fn note_thumbs(&mut self, root: &Path, mut thumbs: Vec<String>, count: u64) {
        thumbs.retain(|k| crate::state::recents::is_cache_key(k));
        thumbs.truncate(crate::state::recents::RECENT_THUMBS);
        if self.is_inbox_dir(root) {
            let Some((uid, _)) = self.inbox_dir() else {
                return;
            };
            let card = InboxCard {
                uid,
                name: self.inbox(),
                count: Some(count),
                thumbs,
            };
            if self.list.inbox_card.as_ref() != Some(&card) {
                self.list.inbox_card = Some(card);
                self.save_list();
                self.emit_libraries();
            }
            return;
        }
        let Ok(root) = paths::norm(root) else { return };
        let Some(i) = self.libs.iter().position(|l| {
            let lr = paths::norm(&l.root).unwrap_or_else(|_| l.root.clone());
            paths::contains(&lr, &root) && paths::contains(&root, &lr)
        }) else {
            return;
        };
        if self.meta[i].thumbs == thumbs {
            return;
        }
        self.meta[i].thumbs = thumbs;
        self.save_list();
        self.emit_libraries();
    }

    pub(super) fn drain_counts(&mut self) {
        while let Ok((id, n)) = self.count_rx.try_recv() {
            self.apply_count(id, n);
        }
    }

    // ---------- 加载 ----------

    pub fn load_all(&mut self) {
        self.list = match list::load_checked(&self.config_dir) {
            Some(l) => l,
            None => {
                // 读不出的清单留底，不让下面写出的空清单盖掉；留不了底就这次不写清单。
                self.list_frozen = list::retire_bad(&self.config_dir).is_err();
                ListFile::default()
            }
        };
        let entries = std::mem::take(&mut self.list.libraries);
        for e in entries {
            let i = self.push_lib(PathBuf::from(&e.path), e.uid, e.count, Items::new());
            self.meta[i].thumbs = e.thumbs;
            self.open_lib(i);
        }
        self.save_list();
        self.emit_libraries();
    }

    pub(super) fn push_lib(
        &mut self,
        root: PathBuf,
        uid: String,
        count: Option<u64>,
        items: Items,
    ) -> usize {
        self.next_id += 1;
        self.libs.push(Lib {
            id: LibraryId(self.next_id),
            root,
            items,
            writable: false,
        });
        self.meta.push(Meta::new(uid, count));
        self.libs.len() - 1
    }

    /// 读入（或重新读入）一个素材库，与内存里已有的逐项合并；就绪时再合并冲突副本并核对。
    pub(super) fn open_lib(&mut self, i: usize) {
        let root = self.libs[i].root.clone();
        if !root.is_dir() {
            self.set_state(i, LibState::Offline);
            return;
        }
        let dir = root.join(GLANCE_DIR);
        let mut restored = false;
        let (doc, notice, read_only) = match store::load(&dir) {
            Loaded::Fresh => (None, None, false),
            Loaded::Ok(doc, _) => (Some(doc), None, false),
            Loaded::Restored { doc, .. } => {
                restored = true;
                (Some(doc), Some(NoticeCode::Restored), false)
            }
            Loaded::ReadOnly(doc, _) => (Some(doc), Some(NoticeCode::ReadOnly), true),
            // 主文件与备份都读不出：不写，免得把空结果写回去。
            Loaded::Unreadable => (None, Some(NoticeCode::ReadOnly), true),
        };
        self.meta[i].stamp = store::stamp(&dir);
        if let Some(doc) = doc {
            let before = self.libs[i].items.clone();
            let merged = store::merge(&before, &doc.items);
            // 从备份恢复的要写回主文件，否则每次启动都读坏主文件、再提示一次。
            if merged != doc.items || restored {
                self.meta[i].dirty = true;
            }
            self.libs[i].items = merged;
            if !doc.uid.is_empty() && doc.uid != self.meta[i].uid {
                self.meta[i].uid = doc.uid;
            }
            let keys = diff_keys(self.libs[i].id, &before, &self.libs[i].items);
            self.emit_annots(&keys);
        }
        self.set_state(
            i,
            if read_only {
                LibState::ReadOnly
            } else {
                LibState::Ready
            },
        );
        if let Some(code) = notice {
            self.notice(code, i);
        }
        if !read_only {
            self.merge_conflicts(i);
            self.check_lib(i);
        }
        self.mirror_lib(i);
    }

    /// 合并 `.glance` 里的网盘冲突副本，改名为 `merged-…` 留着。
    pub(super) fn merge_conflicts(&mut self, i: usize) {
        let dir = self.libs[i].root.join(GLANCE_DIR);
        let mut merged_any = false;
        for p in store::conflict_copies(&dir) {
            let Ok(bytes) = std::fs::read(&p) else {
                continue;
            };
            // 读不出或格式更新的副本不动，留给用户。
            let Ok(doc) = store::parse(&bytes) else {
                continue;
            };
            let before = self.libs[i].items.clone();
            self.libs[i].items = store::merge(&before, &doc.items);
            let keys = diff_keys(self.libs[i].id, &before, &self.libs[i].items);
            self.touched(&keys, true);
            let _ = store::retire_conflict(&p);
            merged_any = true;
        }
        if merged_any {
            self.meta[i].dirty = true;
            self.notice(NoticeCode::Merged, i);
        }
    }

    /// 核对与按内容认回（设计 7.3），没有离开项以外的文件可用时整个列一遍素材库。
    pub(super) fn check_lib(&mut self, i: usize) {
        let root = self.libs[i].root.clone();
        if let Some(n) = self.check_lib_with(i, &mut || list_files(&root))
            && n > 0
        {
            self.meta[i].count = Some(n);
        }
    }

    /// 核对的主体；`list` 给出库里的图片（只在有离开项时调用）。
    /// 根目录不在时改为离线、不核对（否则全部记录会一次变成离开项），返回 `None`；
    /// 否则返回 `list` 给出的图片数（没调用为 0）。
    pub(super) fn check_lib_with(
        &mut self,
        i: usize,
        list: &mut dyn FnMut() -> Vec<FileInfo>,
    ) -> Option<u64> {
        if self.meta[i].state != LibState::Ready {
            return Some(0);
        }
        if !self.libs[i].root.is_dir() {
            self.set_state(i, LibState::Offline);
            self.emit_libraries();
            return None;
        }
        let report = recover::check(&mut self.libs, i, now_ms(), &RealDisk, list, &|| false);
        let id = self.libs[i].id;
        self.touched(&report.touched, true);
        for k in report.need_fp {
            self.queue_fp(id, k);
        }
        Some(report.count)
    }

    // ---------- 写盘与外部检查 ----------

    /// 防抖已到（或 `force`）的脏库写盘；写前主文件变了就先读入合并。
    pub fn write_dirty(&mut self, force: bool) {
        for i in 0..self.libs.len() {
            let m = &self.meta[i];
            if !m.dirty {
                continue;
            }
            match m.state {
                LibState::Ready if force || m.changed_at.elapsed() >= DEBOUNCE => self.write_one(i),
                LibState::ReadOnly => {
                    self.meta[i].dirty = false;
                    self.meta[i].edited = false;
                    self.release_collected(i);
                }
                _ => {}
            }
        }
    }

    pub(super) fn write_one(&mut self, i: usize) {
        let root = self.libs[i].root.clone();
        if !root.is_dir() {
            // 不能让 create_dir_all 把已经不在的根目录重新建出来。
            self.set_state(i, LibState::Offline);
            self.emit_libraries();
            return;
        }
        let dir = root.join(GLANCE_DIR);
        let cur = store::stamp(&dir);
        if cur.is_some() && cur != self.meta[i].stamp {
            match store::load(&dir) {
                Loaded::Ok(doc, _) | Loaded::Restored { doc, .. } => {
                    let before = self.libs[i].items.clone();
                    self.libs[i].items = store::merge(&before, &doc.items);
                    let keys = diff_keys(self.libs[i].id, &before, &self.libs[i].items);
                    self.mirror_keys(&keys);
                    self.emit_annots(&keys);
                    if !keys.is_empty() {
                        self.emit(LibraryEvent::Tags);
                    }
                }
                Loaded::ReadOnly(doc, _) => {
                    // 已知限制：写盘前别的机器先写出了更新的格式，这里未写出的改动只能丢掉，
                    // 不能把新格式的字段写丢（记在后续事项）。
                    self.libs[i].items = doc.items;
                    self.mirror_lib(i);
                    self.set_state(i, LibState::ReadOnly);
                    self.meta[i].dirty = false;
                    self.release_collected(i);
                    self.notice(NoticeCode::ReadOnly, i);
                    self.emit_libraries();
                    return;
                }
                Loaded::Fresh | Loaded::Unreadable => {}
            }
        }
        let doc = Doc {
            format: store::FORMAT,
            uid: self.meta[i].uid.clone(),
            items: self.libs[i].items.clone(),
        };
        match store::save(&dir, &doc) {
            Ok(st) => {
                let m = &mut self.meta[i];
                m.stamp = Some(st);
                m.dirty = false;
                m.edited = false;
                m.write_failed = false;
                // 标注已落盘：这时才删对应的待登记记录（反目标 1）。
                self.drop_collected(i);
            }
            Err(_) => {
                // 保留脏标记，隔一个防抖周期再试；同一段失败只提示一次。
                self.meta[i].changed_at = Instant::now();
                if !self.meta[i].write_failed {
                    self.meta[i].write_failed = true;
                    self.notice(NoticeCode::WriteFailed, i);
                }
            }
        }
    }

    /// 每条消息后：收后台计数、到点做外部检查、写到期的脏库。
    pub fn tick(&mut self) {
        self.drain_counts();
        if self.last_check.elapsed() >= CHECK_EVERY {
            self.external_check();
        }
        self.write_dirty(false);
    }

    /// 定时与窗口获得焦点时（设计 8.2）：根目录在不在、主文件有没有被别人改过、有没有冲突副本。
    pub fn external_check(&mut self) {
        self.last_check = Instant::now();
        let mut list_changed = false;
        for i in 0..self.libs.len() {
            let root = self.libs[i].root.clone();
            let dir = root.join(GLANCE_DIR);
            match self.meta[i].state {
                LibState::Offline | LibState::Loading => {
                    if root.is_dir() {
                        self.open_lib(i);
                        list_changed = true;
                    }
                }
                LibState::Ready => {
                    if !root.is_dir() {
                        self.set_state(i, LibState::Offline);
                        list_changed = true;
                        continue;
                    }
                    let cur = store::stamp(&dir);
                    if cur.is_some() && cur != self.meta[i].stamp {
                        self.reload(i, cur);
                        if self.meta[i].state != LibState::Ready {
                            list_changed = true;
                            continue;
                        }
                    }
                    self.merge_conflicts(i);
                }
                LibState::ReadOnly => {
                    if !root.is_dir() {
                        self.set_state(i, LibState::Offline);
                        list_changed = true;
                    } else if store::stamp(&dir) != self.meta[i].stamp {
                        // 也许已被更新的 Glance 降回能读的格式：重新判断。
                        self.open_lib(i);
                        list_changed = self.meta[i].state != LibState::ReadOnly;
                    }
                }
            }
        }
        if list_changed {
            self.emit_libraries();
        }
        // 库上线后补登记：收件进程写下、当时没能应用的记录（设计 8 节）。
        let items = crate::collect::queue::read_all(&self.config_dir);
        if !items.is_empty() {
            self.collected(items, self.started_ms);
        }
    }

    /// 主文件被别人改过：读入并合并。
    pub(super) fn reload(&mut self, i: usize, cur: Option<FileStamp>) {
        let dir = self.libs[i].root.join(GLANCE_DIR);
        let (doc, restored) = match store::load(&dir) {
            Loaded::Ok(doc, _) => (doc, false),
            // 从备份恢复的也要写回主文件。
            Loaded::Restored { doc, .. } => (doc, true),
            Loaded::ReadOnly(doc, st) => {
                // 已知限制：同上，内存里还没写出的改动随之作废。
                self.libs[i].items = doc.items;
                self.mirror_lib(i);
                self.meta[i].stamp = Some(st);
                self.set_state(i, LibState::ReadOnly);
                self.release_collected(i);
                self.notice(NoticeCode::ReadOnly, i);
                return;
            }
            Loaded::Fresh | Loaded::Unreadable => return,
        };
        let before = self.libs[i].items.clone();
        let merged = store::merge(&before, &doc.items);
        if merged != doc.items || restored {
            self.meta[i].dirty = true;
        }
        self.libs[i].items = merged;
        self.meta[i].stamp = cur;
        let keys = diff_keys(self.libs[i].id, &before, &self.libs[i].items);
        self.mirror_keys(&keys);
        self.emit_annots(&keys);
        if !keys.is_empty() {
            self.emit(LibraryEvent::Tags);
        }
    }

    /// 处理完待补指纹（至多用一半时间）与后台计数，再把脏库全部写出。
    pub fn flush(&mut self, deadline: Instant) {
        // 用户的改动先写出：补指纹（一个大文件就可能很久）与后台计数都排在后面，
        // 退出时主线程到期就不等了。
        self.write_dirty(true);
        let now = Instant::now();
        let span = deadline.saturating_duration_since(now);
        let fp_until = now + span / 2;
        while self.has_fp_work() && Instant::now() < fp_until {
            self.fill_fps(1);
        }
        let count_until = now + span * 3 / 4;
        while self.counting > 0 {
            let left = count_until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            match self.count_rx.recv_timeout(left) {
                Ok((id, n)) => self.apply_count(id, n),
                Err(_) => break,
            }
        }
        // 补出来的指纹与计数再写一次（剩下的时间够就写完）。
        self.write_dirty(true);
    }

    // ---------- 文件跟随 ----------

    pub fn notify(&mut self, changes: &[Change]) {
        let keys = follow::apply(&mut self.libs, changes, now_ms(), &RealDisk);
        self.touched(&keys, true);
    }

    // ---------- 查询 ----------

    /// 图所在的、不离线的素材库下标与键。
    pub(super) fn locate_online(&self, id: FileId) -> Option<(usize, String)> {
        let path = self.registry.path(id)?;
        follow::locate(&self.libs, &path)
            .filter(|(i, _)| matches!(self.meta[*i].state, LibState::Ready | LibState::ReadOnly))
    }

    pub fn get(&self, id: FileId) -> Option<AnnotFull> {
        let (i, key) = self.locate_online(id)?;
        let rec = self.libs[i].items.get(&key).filter(|r| r.is_live());
        Some(AnnotFull {
            library: self.libs[i].id.0,
            tags: rec.map(|r| r.tags.clone()).unwrap_or_default(),
            rating: rec.and_then(|r| r.rating),
            note: rec.and_then(|r| r.note.clone()),
            source: rec.and_then(|r| r.source.clone()),
        })
    }

    /// 离线或只读、做不了改名与删除的素材库名。
    pub(super) fn skipped_names(&self) -> Vec<String> {
        (0..self.libs.len())
            .filter(|i| self.meta[*i].state != LibState::Ready)
            .map(|i| lib_name(&self.libs[i].root))
            .collect()
    }

    pub(super) fn is_ready(&self, i: usize) -> bool {
        self.meta[i].state == LibState::Ready
    }

    pub(super) fn is_read_only(&self, i: usize) -> bool {
        self.meta[i].state == LibState::ReadOnly
    }

    pub(super) fn readable(&self, i: usize) -> bool {
        matches!(self.meta[i].state, LibState::Ready | LibState::ReadOnly)
    }
}
