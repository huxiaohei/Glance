//! 一次“打开目录”的完整流程：扫描登记、分批推送、补齐尺寸。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use super::details::file_meta;
use super::events::{CatalogEvent, Dim, Entry, OpenError};
use super::reconcile::FsHint;
use super::registry::{FileId, Registry};
use super::scan::{Stamp, is_image_path, scan_with_dirs};
use super::watch::SessionMsg;
use crate::decode::{CodecState, Decoder};
use crate::search::worker::{EntryMeta, KnownItems};

#[derive(Debug, Clone, PartialEq)]
pub struct OpenTarget {
    pub root: PathBuf,
    pub recursive: bool,
    pub focus_file: Option<PathBuf>,
}

/// 目录 → 以它为根，recursive 取调用方给的值。
/// 图片文件 → 以父目录为根，recursive 固定为 false，focus_file 为该文件。
/// 不存在 → NotFound；存在但既非目录也非支持的图片 → NotAnImage；
/// 元数据读不出（如无权限）→ Unreadable。
///
/// 非 Windows 上根目录取规范路径（解开符号链接，macOS 上如 /var → /private/var），
/// 因为监听器报告的是规范路径，登记表、已知条目与监听事件必须是同一种形式；
/// focus_file 为规范化的父目录加原文件名。Windows 上保持原样（规范化会加 `\\?\` 前缀）。
/// 显示用的名字另见 [`root_display_name`]。
pub fn resolve_open_target(path: &Path, recursive: bool) -> Result<OpenTarget, OpenError> {
    let meta = std::fs::metadata(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => OpenError::NotFound,
        _ => OpenError::Unreadable,
    })?;
    if meta.is_dir() {
        return Ok(OpenTarget {
            root: canonical_dir(path)?,
            recursive,
            focus_file: None,
        });
    }
    if meta.is_file() && is_image_path(path) {
        let parent = path.parent().ok_or(OpenError::NotAnImage)?;
        let name = path.file_name().ok_or(OpenError::NotAnImage)?;
        let root = canonical_dir(parent)?;
        return Ok(OpenTarget {
            focus_file: Some(root.join(name)),
            root,
            recursive: false,
        });
    }
    Err(OpenError::NotAnImage)
}

/// 目录会话与添加面板“其他文件夹”共用的规范化：同一文件不论经哪种写法打开，登记成同一个 `FileId`。
#[cfg(not(windows))]
pub(crate) fn canonical_dir(dir: &Path) -> Result<PathBuf, OpenError> {
    std::fs::canonicalize(dir).map_err(|_| OpenError::Unreadable)
}

#[cfg(windows)]
pub(crate) fn canonical_dir(dir: &Path) -> Result<PathBuf, OpenError> {
    Ok(dir.to_path_buf())
}

/// 界面上显示的根目录名：取用户给的路径（打开图片时取其父目录）的最后一级，
/// 所以经符号链接打开的目录显示链接自己的名字；取不到（如 `/`）时用根目录完整路径。
pub fn root_display_name(requested: &Path, target: &OpenTarget) -> String {
    let base = if target.focus_file.is_some() {
        requested.parent()
    } else {
        Some(requested)
    };
    base.and_then(Path::file_name)
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| target.root.to_string_lossy().into_owned())
}

pub const DIMS_BATCH: usize = 256;

pub(crate) fn rel_path(root: &Path, path: &Path) -> String {
    let rel = path.strip_prefix(root).unwrap_or(path);
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// 一次完整的打开：扫描并登记，逐批发 Batch，结束发 Done，随后只读文件头
/// 并行补齐尺寸与拍摄时间（尺寸按 EXIF 方向转正后的显示尺寸，见 [`display_size`]），分批发 Dims（尺寸与拍摄时间
/// 都读不出的文件不出现在 Dims 里，只读到其一的文件仍会出现，缺的那项为空）；每批之后发 MetaProgress，读完那条带 finished。
/// 取消是尽力而为：cancel 置位后会尽快停止，但已在途的少量事件仍可能发出；
/// 它们带着旧的 generation，消费方据此丢弃。
///
/// 返回已登记并推送给前端的条目（路径 → id 与扫描时的版本）与扫描到的文件夹（绝对路径），
/// 供之后的监听比对；`Dirs` 事件都在 `Done` 之前发出；扫描期间被取消时两者都为空。
pub fn run(
    generation: u32,
    target: &OpenTarget,
    registry: &Registry,
    cancel: &AtomicBool,
    emit: &(dyn Fn(CatalogEvent) + Sync),
) -> RunResult {
    let cancelled = || RunResult {
        files: HashMap::new(),
        dirs: Vec::new(),
    };
    // 每次发出前检查取消；取消是尽力而为，见上方文档注释
    let send = |event: CatalogEvent| -> bool {
        if cancel.load(Ordering::Relaxed) {
            return false;
        }
        emit(event);
        true
    };

    let mut registered: Vec<(u32, PathBuf)> = Vec::new();
    let mut known: HashMap<PathBuf, (u32, Stamp)> = HashMap::new();
    let mut emitted = 0usize;
    let mut all_dirs: Vec<PathBuf> = Vec::new();
    scan_with_dirs(
        &target.root,
        target.recursive,
        cancel,
        &mut |batch| {
            let entries: Vec<Entry> = batch
                .into_iter()
                .map(|item| {
                    let id = registry.register(&item.path).0;
                    let rel_path = rel_path(&target.root, &item.path);
                    let stamp = Stamp {
                        size: item.size,
                        mtime_ms: item.mtime_ms,
                    };
                    known.insert(item.path.clone(), (id, stamp));
                    registered.push((id, item.path));
                    Entry {
                        id,
                        rel_path,
                        size: item.size,
                        mtime_ms: item.mtime_ms,
                        score: None,
                        dup: None,
                    }
                })
                .collect();
            let n = entries.len();
            if send(CatalogEvent::Batch {
                generation,
                entries,
            }) {
                emitted += n;
            }
        },
        &mut |dirs| {
            let rels = dirs.iter().map(|d| rel_path(&target.root, d)).collect();
            all_dirs.extend(dirs);
            send(CatalogEvent::Dirs {
                generation,
                dirs: rels,
            });
        },
    );
    if !send(CatalogEvent::Done {
        generation,
        total: emitted,
    }) {
        return cancelled();
    }

    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    let total = registered.len();
    let chunk_len = total.div_ceil(threads).max(1);
    // 已处理的文件数（读不出的也算）；进度在锁内读取并发送，保证发出的 done 不减
    let processed = AtomicUsize::new(0);
    let progress_lock = Mutex::new(());
    std::thread::scope(|scope| {
        for chunk in registered.chunks(chunk_len) {
            let send = &send;
            let processed = &processed;
            let progress_lock = &progress_lock;
            scope.spawn(move || {
                let mut items: Vec<Dim> = Vec::new();
                for (id, path) in chunk {
                    if cancel.load(Ordering::Relaxed) {
                        return;
                    }
                    let m = file_meta(path);
                    if m.dims.is_some() || m.shot_ms.is_some() {
                        items.push(Dim {
                            id: *id,
                            w: m.dims.map(|d| d.0),
                            h: m.dims.map(|d| d.1),
                            shot: m.shot_ms,
                        });
                    }
                    if items.len() >= DIMS_BATCH
                        && !send(CatalogEvent::Dims {
                            generation,
                            items: std::mem::take(&mut items),
                        })
                    {
                        return;
                    }
                    let n = processed.fetch_add(1, Ordering::Relaxed) + 1;
                    if n.is_multiple_of(DIMS_BATCH) {
                        // 先送出已读到的，进度不会领先于它们
                        if !items.is_empty()
                            && !send(CatalogEvent::Dims {
                                generation,
                                items: std::mem::take(&mut items),
                            })
                        {
                            return;
                        }
                        let _guard = progress_lock.lock().unwrap();
                        let done = processed.load(Ordering::Relaxed);
                        if !send(CatalogEvent::MetaProgress {
                            generation,
                            done,
                            total,
                            finished: false,
                        }) {
                            return;
                        }
                    }
                }
                if !items.is_empty() {
                    send(CatalogEvent::Dims { generation, items });
                }
            });
        }
    });
    if !send(CatalogEvent::MetaProgress {
        generation,
        done: total,
        total,
        finished: true,
    }) {
        return cancelled();
    }
    if cancel.load(Ordering::Relaxed) {
        return cancelled();
    }
    RunResult {
        files: known,
        dirs: all_dirs,
    }
}

/// [`run`] 的结果：已登记的文件与扫描到的文件夹。
pub struct RunResult {
    pub files: HashMap<PathBuf, (u32, Stamp)>,
    pub dirs: Vec<PathBuf>,
}

/// 当前目录会话已推给前端的条目（与前端看到的一致，随事件更新）：“当前文件夹”搜索懒建索引时用。
#[derive(Default)]
pub struct Known {
    generation: u32,
    root: PathBuf,
    recursive: bool,
    /// FileId → （相对根的 `/` 分隔路径，大小、修改时间、尺寸、拍摄时间）。
    items: HashMap<u32, (String, EntryMeta)>,
    /// 每换一次会话或收一条本会话的条目事件加一：没变就不必重新核对。
    version: u64,
    /// 本会话的扫描已完成（收到了 `Done`）：之前的快照只是已扫到的一部分。
    complete: bool,
}

impl Known {
    fn reset(&mut self, generation: u32, root: PathBuf, recursive: bool) {
        *self = Known {
            generation,
            root,
            recursive,
            items: HashMap::new(),
            version: self.version + 1,
            complete: false,
        };
    }

    /// `generation` 是这份快照的会话时，取全部条目（绝对路径）与扫描是否已完成。
    pub fn items_of(&self, generation: u32) -> Option<KnownItems> {
        (self.generation == generation).then(|| KnownItems {
            items: self
                .items
                .iter()
                .map(|(&id, (rel, m))| {
                    let mut p = self.root.clone();
                    p.extend(rel.split('/'));
                    (FileId(id), p, *m)
                })
                .collect(),
            complete: self.complete,
        })
    }

    /// 按会话推给前端的事件更新；别的会话的事件不管。
    pub fn apply(&mut self, ev: &CatalogEvent) {
        let mine = match ev {
            CatalogEvent::Batch { generation, .. }
            | CatalogEvent::Done { generation, .. }
            | CatalogEvent::Dims { generation, .. }
            | CatalogEvent::Removed { generation, .. }
            | CatalogEvent::Renamed { generation, .. } => *generation == self.generation,
            _ => false,
        };
        if mine {
            self.version += 1;
        }
        match ev {
            CatalogEvent::Batch {
                generation,
                entries,
            } if *generation == self.generation => {
                for e in entries {
                    let it = self
                        .items
                        .entry(e.id)
                        .or_insert_with(|| (String::new(), EntryMeta::default()));
                    it.0.clone_from(&e.rel_path);
                    it.1.size = e.size;
                    it.1.mtime_ms = e.mtime_ms;
                }
            }
            CatalogEvent::Done { generation, .. } if *generation == self.generation => {
                self.complete = true;
            }
            CatalogEvent::Dims { generation, items } if *generation == self.generation => {
                for d in items {
                    if let Some(it) = self.items.get_mut(&d.id) {
                        if let (Some(w), Some(h)) = (d.w, d.h) {
                            (it.1.w, it.1.h) = (w, h);
                        }
                        it.1.shot_ms = d.shot;
                    }
                }
            }
            CatalogEvent::Removed { generation, ids } if *generation == self.generation => {
                for id in ids {
                    self.items.remove(id);
                }
            }
            CatalogEvent::Renamed { generation, items } if *generation == self.generation => {
                for r in items {
                    if let Some(it) = self.items.get_mut(&r.id) {
                        it.0.clone_from(&r.rel_path);
                    }
                }
            }
            _ => {}
        }
    }
}

/// 当前会话的根、是否含子目录与条目（绝对路径）。
pub type KnownSnapshot = (PathBuf, bool, Vec<(FileId, PathBuf, EntryMeta)>);

struct Current {
    generation: u32,
    /// 见过的最大请求序号。
    seen: u64,
    cancel: Option<Arc<AtomicBool>>,
    /// 当前会话的根目录与收件口（attach 之后才有）。
    attached: Option<(PathBuf, Sender<SessionMsg>)>,
    /// 当前会话是否包含子目录。
    recursive: bool,
    /// 搜索会话（虚拟根）里涉及的素材库根；目录会话为 `None`。
    search: Option<Vec<PathBuf>>,
}

/// 管理“当前这一次打开”。
pub struct Sessions {
    current: Mutex<Current>,
    /// 每次打开时重置的系统解码组件状态；生产路径是进程内那一份。
    codecs: &'static CodecState,
    /// 搜索索引线程：文件操作的提示也转给它（没有会话时照样转）。
    index: Mutex<Option<crate::search::Handle>>,
    /// 当前会话的条目快照：`attach_scoped` 时清空，会话线程发事件时更新。
    known: Arc<Mutex<Known>>,
}

impl Default for Sessions {
    fn default() -> Self {
        Self::with_codecs(Decoder::SYSTEM.codecs)
    }
}

impl Sessions {
    /// 测试用自己的一份解码组件状态。
    pub(crate) fn with_codecs(codecs: &'static CodecState) -> Self {
        Self {
            current: Mutex::new(Current {
                generation: 0,
                seen: 0,
                cancel: None,
                attached: None,
                recursive: false,
                search: None,
            }),
            codecs,
            index: Mutex::new(None),
            known: Arc::default(),
        }
    }

    /// 接上索引线程：之后 [`Sessions::hint`] 同时转给它。
    pub fn set_index(&self, h: crate::search::Handle) {
        *self.index.lock().unwrap() = Some(h);
    }

    /// 记下见过的最大序号，不取消任何会话。
    pub fn note(&self, seq: u64) {
        let mut cur = self.current.lock().unwrap();
        cur.seen = cur.seen.max(seq);
    }

    /// `seq` 小于见过的最大序号时返回 `None`（已有更新的请求），不动当前会话；
    /// 否则取消上一次并返回新的代号与取消标志。
    pub fn begin(&self, seq: u64) -> Option<(u32, Arc<AtomicBool>)> {
        let mut cur = self.current.lock().unwrap();
        if seq < cur.seen {
            return None;
        }
        cur.seen = seq;
        if let Some(prev) = cur.cancel.take() {
            prev.store(true, Ordering::Relaxed);
        }
        cur.attached = None;
        cur.search = None;
        cur.generation += 1;
        // 每次打开（启动参数、拖入、最近目录、对话框、刷新）都重新探测系统解码组件：
        // 用户可能刚装好组件。
        self.codecs.reset();
        let cancel = Arc::new(AtomicBool::new(false));
        cur.cancel = Some(cancel.clone());
        Some((cur.generation, cancel))
    }

    /// begin 之后调用：记下当前会话的根目录、是否含子目录与收件口。下一次 begin 时清掉。
    /// `generation` 已不是当前会话（期间又有新的 begin）时忽略。
    pub fn attach_scoped(
        &self,
        generation: u32,
        root: PathBuf,
        recursive: bool,
        tx: Sender<SessionMsg>,
    ) {
        let mut cur = self.current.lock().unwrap();
        if cur.generation == generation && cur.cancel.is_some() {
            self.known.lock().unwrap_or_else(|e| e.into_inner()).reset(
                generation,
                root.clone(),
                recursive,
            );
            cur.attached = Some((root, tx));
            cur.recursive = recursive;
            cur.search = None;
        }
    }

    /// begin 之后调用：当前会话是搜索会话（虚拟根，见 `search::session`）。根记为空路径：
    /// 代号照常可比，[`root`](Self::root) 为 `None`，[`contains`](Self::contains) 恒为 false，
    /// 不进“当前文件夹”的条目快照；`libs` 是会话涉及的素材库根（批量输出用）。
    /// 提示照常转给索引线程，再由会话线程按索引的变化重算。
    pub fn attach_virtual(&self, generation: u32, libs: Vec<PathBuf>, tx: Sender<SessionMsg>) {
        let mut cur = self.current.lock().unwrap();
        if cur.generation == generation && cur.cancel.is_some() {
            self.known
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .reset(0, PathBuf::new(), true);
            cur.attached = Some((PathBuf::new(), tx));
            cur.recursive = true;
            cur.search = Some(libs);
        }
    }

    /// 批量的输出根：目录会话是会话根，搜索会话是涉及的素材库根；没有会话时为 `None`。
    pub fn out_roots(&self) -> Option<crate::batch::plan::OutRoots> {
        use crate::batch::plan::OutRoots;
        let cur = self.current.lock().unwrap();
        let (root, _) = cur.attached.as_ref()?;
        Some(match &cur.search {
            Some(libs) => OutRoots::Libraries(libs.clone()),
            None => OutRoots::Folder(root.clone()),
        })
    }

    /// 条目快照的写入端：会话线程把发给前端的每条事件也交给它（[`Known::apply`]）。
    pub fn known_sink(&self) -> Arc<Mutex<Known>> {
        self.known.clone()
    }

    /// `generation` 是当前会话时，取它的根、是否含子目录与全部条目；否则 `None`。
    pub fn known_of(&self, generation: u32) -> Option<KnownSnapshot> {
        let (root, recursive, _) = self.known_head(generation)?;
        let items = self.lock_known().items_of(generation)?.items;
        Some((root, recursive, items))
    }

    fn lock_known(&self) -> std::sync::MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `generation` 是当前会话时，取它的根、是否含子目录与快照版本（不复制条目）。
    pub fn known_head(&self, generation: u32) -> Option<(PathBuf, bool, u64)> {
        if self.current().map(|c| c.0) != Some(generation) {
            return None;
        }
        let k = self.lock_known();
        (k.generation == generation).then(|| (k.root.clone(), k.recursive, k.version))
    }

    /// 只留当前会话（`generation`）里有的文件，次序不变；会话已换时 `None`。
    pub fn known_retain<T>(
        &self,
        generation: u32,
        items: Vec<(FileId, T)>,
    ) -> Option<Vec<(FileId, T)>> {
        if self.current().map(|c| c.0) != Some(generation) {
            return None;
        }
        let k = self.lock_known();
        (k.generation == generation).then(|| {
            items
                .into_iter()
                .filter(|(id, _)| k.items.contains_key(&id.0))
                .collect()
        })
    }

    /// 测试用：含子目录的 [`attach_scoped`](Self::attach_scoped)。
    #[cfg(test)]
    pub fn attach(&self, generation: u32, root: PathBuf, tx: Sender<SessionMsg>) {
        self.attach_scoped(generation, root, true, tx);
    }

    /// path 是否落在当前会话的范围里（与监听的范围一致：根之下、未被跳过、不含子目录时须是根的直接下级）。
    /// 没有会话时为 false。
    pub fn contains(&self, path: &Path) -> bool {
        let cur = self.current.lock().unwrap();
        let Some((root, _)) = &cur.attached else {
            return false;
        };
        if cur.search.is_some() {
            return false;
        }
        path != root
            && path.starts_with(root)
            && (cur.recursive || path.parent() == Some(root.as_path()))
            && !crate::catalog::scan::is_skipped_path(root, path)
    }

    /// 当前会话的根目录；没有会话或是搜索会话（没有真实的根）时返回 None。
    pub fn root(&self) -> Option<PathBuf> {
        let cur = self.current.lock().unwrap();
        if cur.search.is_some() {
            return None;
        }
        cur.attached.as_ref().map(|(root, _)| root.clone())
    }

    /// 当前会话的代号与根目录；没有已 attach 的会话返回 None。搜索会话的根是空路径。
    pub fn current(&self) -> Option<(u32, PathBuf)> {
        let cur = self.current.lock().unwrap();
        cur.attached
            .as_ref()
            .map(|(root, _)| (cur.generation, root.clone()))
    }

    /// 把提示投给当前会话；没有会话或会话已结束时什么都不做。
    /// 索引线程不看会话，有没有会话都转给它。
    pub fn hint(&self, hints: Vec<FsHint>) {
        if let Some(ix) = self.index.lock().unwrap().as_ref() {
            ix.hints(hints.clone());
        }
        let cur = self.current.lock().unwrap();
        if let Some((_, tx)) = &cur.attached {
            // 会话线程已退出时发送失败，不是错误
            let _ = tx.send(SessionMsg::Hints(hints));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glance_imaging::{RgbaView, encode_png_lossless};
    use std::collections::BTreeSet;
    use std::fs;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let data = vec![255u8; (w * h * 4) as usize];
        encode_png_lossless(
            RgbaView {
                width: w,
                height: h,
                data: &data,
            },
            None,
        )
        .unwrap()
    }

    /// 期望的根目录形式：非 Windows 上是规范路径（macOS 的临时目录在 /private/var 下）。
    fn canonical(p: &Path) -> PathBuf {
        if cfg!(windows) {
            p.to_path_buf()
        } else {
            fs::canonicalize(p).unwrap()
        }
    }

    #[test]
    fn directory_target_keeps_requested_recursion() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        assert_eq!(
            resolve_open_target(dir, true).unwrap(),
            OpenTarget {
                root: canonical(dir),
                recursive: true,
                focus_file: None
            }
        );
        assert!(!resolve_open_target(dir, false).unwrap().recursive);
    }

    #[test]
    fn image_target_opens_parent_non_recursively() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let file = dir.join("a.PNG");
        fs::write(&file, png(1, 1)).unwrap();
        assert_eq!(
            resolve_open_target(&file, true).unwrap(),
            OpenTarget {
                root: canonical(dir),
                recursive: false,
                focus_file: Some(canonical(dir).join("a.PNG"))
            }
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_directory_resolves_to_its_canonical_form() {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real");
        fs::create_dir(&real).unwrap();
        fs::write(real.join("a.png"), png(1, 1)).unwrap();
        let link = tmp.path().join("链接");
        std::os::unix::fs::symlink(&real, &link).unwrap();

        let target = resolve_open_target(&link, true).unwrap();
        assert_eq!(target.root, fs::canonicalize(&real).unwrap());
        assert_eq!(root_display_name(&link, &target), "链接");

        let by_file = resolve_open_target(&link.join("a.png"), true).unwrap();
        assert_eq!(by_file.root, target.root);
        assert_eq!(by_file.focus_file, Some(target.root.join("a.png")));
        assert_eq!(root_display_name(&link.join("a.png"), &by_file), "链接");
    }

    #[test]
    fn root_display_name_falls_back_to_the_root_path() {
        let target = OpenTarget {
            root: PathBuf::from("/"),
            recursive: false,
            focus_file: None,
        };
        assert_eq!(root_display_name(Path::new("/"), &target), "/");
    }

    #[test]
    fn run_returns_what_it_registered_and_nothing_after_cancel() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        fs::write(dir.join("a.png"), png(4, 2)).unwrap();
        fs::write(dir.join("b.png"), png(1, 1)).unwrap();
        let registry = Registry::default();
        let target = OpenTarget {
            root: dir.to_path_buf(),
            recursive: false,
            focus_file: None,
        };

        let known = run(1, &target, &registry, &AtomicBool::new(false), &|_| {}).files;
        assert_eq!(known.len(), 2);
        let a = dir.join("a.png");
        let (id, stamp) = known[&a];
        assert_eq!(
            registry.path(crate::catalog::registry::FileId(id)),
            Some(a.clone())
        );
        assert_eq!(Some(stamp), crate::catalog::scan::stamp_of(&a));

        let cancel = AtomicBool::new(false);
        let res = run(2, &target, &registry, &cancel, &|_| {
            cancel.store(true, Ordering::Relaxed)
        });
        assert!(res.files.is_empty() && res.dirs.is_empty());
    }

    #[test]
    fn run_emits_dirs_before_done_and_returns_them() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        fs::create_dir_all(dir.join("empty")).unwrap();
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("sub/a.png"), png(2, 2)).unwrap();
        let target = OpenTarget {
            root: dir.to_path_buf(),
            recursive: true,
            focus_file: None,
        };
        let events = Mutex::new(Vec::new());
        let res = run(
            3,
            &target,
            &Registry::default(),
            &AtomicBool::new(false),
            &|e| events.lock().unwrap().push(e),
        );
        let events = events.into_inner().unwrap();
        let done = events
            .iter()
            .position(|e| matches!(e, CatalogEvent::Done { .. }))
            .unwrap();
        let mut got: Vec<String> = vec![];
        for (i, e) in events.iter().enumerate() {
            if let CatalogEvent::Dirs { generation, dirs } = e {
                assert_eq!(*generation, 3);
                assert!(i < done);
                got.extend(dirs.clone());
            }
        }
        got.sort();
        assert_eq!(got, vec!["empty", "sub"]);
        let mut dirs = res.dirs.clone();
        dirs.sort();
        assert_eq!(dirs, vec![dir.join("empty"), dir.join("sub")]);
        assert!(res.files.contains_key(&dir.join("sub/a.png")));
    }

    #[test]
    fn bad_targets_are_classified() {
        assert_eq!(
            resolve_open_target(Path::new("/definitely/not/here"), true),
            Err(OpenError::NotFound)
        );
        let tmp = tempfile::tempdir().unwrap();
        let txt = tmp.path().join("notes.txt");
        fs::write(&txt, "hi").unwrap();
        assert_eq!(resolve_open_target(&txt, true), Err(OpenError::NotAnImage));
    }

    #[test]
    fn run_emits_batches_then_done_then_dims() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        fs::write(dir.join("a.png"), png(4, 2)).unwrap();
        fs::create_dir(dir.join("子 目录")).unwrap();
        fs::write(dir.join("子 目录/b.png"), png(3, 5)).unwrap();
        fs::write(dir.join("broken.png"), "x").unwrap();

        let registry = Registry::default();
        let events = Mutex::new(Vec::<CatalogEvent>::new());
        let target = OpenTarget {
            root: dir.to_path_buf(),
            recursive: true,
            focus_file: None,
        };
        run(9, &target, &registry, &AtomicBool::new(false), &|e| {
            events.lock().unwrap().push(e)
        });
        let events = events.into_inner().unwrap();

        let done_at = events
            .iter()
            .position(|e| matches!(e, CatalogEvent::Done { .. }))
            .unwrap();
        assert_eq!(
            events[done_at],
            CatalogEvent::Done {
                generation: 9,
                total: 3
            }
        );
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, CatalogEvent::Done { .. }))
                .count(),
            1
        );
        for (i, e) in events.iter().enumerate() {
            match e {
                CatalogEvent::Batch { .. } | CatalogEvent::Dirs { .. } => assert!(i < done_at),
                CatalogEvent::Dims { .. } => assert!(i > done_at),
                CatalogEvent::Done { .. } | CatalogEvent::MetaProgress { .. } => {}
                other => panic!("打开流程不应发出 {other:?}"),
            }
        }

        let mut rels = BTreeSet::new();
        let mut dims = vec![];
        for e in &events {
            match e {
                CatalogEvent::Batch {
                    generation,
                    entries,
                } => {
                    assert_eq!(*generation, 9);
                    for en in entries {
                        let abs = registry
                            .path(crate::catalog::registry::FileId(en.id))
                            .unwrap();
                        assert_eq!(abs, dir.join(&en.rel_path));
                        rels.insert(en.rel_path.clone());
                    }
                }
                CatalogEvent::Dims { generation, items } => {
                    assert_eq!(*generation, 9);
                    for d in items {
                        let abs = registry
                            .path(crate::catalog::registry::FileId(d.id))
                            .unwrap();
                        dims.push((
                            abs.file_name().unwrap().to_string_lossy().into_owned(),
                            d.w.unwrap(),
                            d.h.unwrap(),
                        ));
                    }
                }
                CatalogEvent::Done { generation, .. } => assert_eq!(*generation, 9),
                CatalogEvent::MetaProgress { generation, .. } => assert_eq!(*generation, 9),
                CatalogEvent::Dirs { generation, .. } => assert_eq!(*generation, 9),
                other => panic!("打开流程不应发出 {other:?}"),
            }
        }
        assert_eq!(
            rels,
            BTreeSet::from([
                "a.png".to_string(),
                "子 目录/b.png".to_string(),
                "broken.png".to_string()
            ])
        );
        dims.sort();
        assert_eq!(
            dims,
            vec![("a.png".to_string(), 4, 2), ("b.png".to_string(), 3, 5)]
        );
    }

    #[test]
    fn run_dims_follow_exif_orientation() {
        use crate::catalog::details::testimg::{ORIENTATION, V, jpeg_with_exif, tiff};
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let t = tiff(&[(ORIENTATION, V::Short(6))], &[]);
        fs::write(dir.join("o6.jpg"), jpeg_with_exif(40, 20, &t)).unwrap();
        let events = Mutex::new(Vec::<CatalogEvent>::new());
        let target = OpenTarget {
            root: dir.to_path_buf(),
            recursive: false,
            focus_file: None,
        };
        run(
            1,
            &target,
            &Registry::default(),
            &AtomicBool::new(false),
            &|e| events.lock().unwrap().push(e),
        );
        let dims: Vec<(u32, u32)> = events
            .into_inner()
            .unwrap()
            .into_iter()
            .filter_map(|e| match e {
                CatalogEvent::Dims { items, .. } => Some(items),
                _ => None,
            })
            .flatten()
            .map(|d| (d.w.unwrap(), d.h.unwrap()))
            .collect();
        assert_eq!(dims, vec![(20, 40)]);
    }

    #[test]
    fn run_stops_after_cancel() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        for i in 0..1201 {
            fs::write(dir.join(format!("{i}.png")), [0u8]).unwrap();
        }
        let registry = Registry::default();
        let cancel = AtomicBool::new(false);
        let events = Mutex::new(Vec::<CatalogEvent>::new());
        let target = OpenTarget {
            root: dir.to_path_buf(),
            recursive: false,
            focus_file: None,
        };
        run(1, &target, &registry, &cancel, &|e| {
            events.lock().unwrap().push(e);
            cancel.store(true, Ordering::Relaxed);
        });
        let events = events.into_inner().unwrap();
        assert_eq!(events.len(), 1);
        assert!(!matches!(events[0], CatalogEvent::Done { .. }));
    }

    #[test]
    fn cancel_during_dims_stops_further_dims() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        for i in 0..(DIMS_BATCH * 3) {
            fs::write(dir.join(format!("{i}.png")), png(1, 1)).unwrap();
        }
        let registry = Registry::default();
        let cancel = AtomicBool::new(false);
        let after_done_dims = Mutex::new(0usize);
        let done_seen = AtomicBool::new(false);
        let target = OpenTarget {
            root: dir.to_path_buf(),
            recursive: false,
            focus_file: None,
        };
        run(1, &target, &registry, &cancel, &|e| match e {
            CatalogEvent::Done { .. } => {
                done_seen.store(true, Ordering::Relaxed);
                cancel.store(true, Ordering::Relaxed);
            }
            CatalogEvent::Dims { .. } if done_seen.load(Ordering::Relaxed) => {
                *after_done_dims.lock().unwrap() += 1;
            }
            _ => {}
        });
        assert_eq!(*after_done_dims.lock().unwrap(), 0);
    }

    fn collect(dir: &Path) -> (Registry, Vec<CatalogEvent>) {
        let registry = Registry::default();
        let events = Mutex::new(Vec::<CatalogEvent>::new());
        let target = OpenTarget {
            root: dir.to_path_buf(),
            recursive: false,
            focus_file: None,
        };
        run(1, &target, &registry, &AtomicBool::new(false), &|e| {
            events.lock().unwrap().push(e)
        });
        (registry, events.into_inner().unwrap())
    }

    #[test]
    fn meta_progress_ends_with_one_finished_after_all_dims() {
        let tmp = tempfile::tempdir().unwrap();
        let n = DIMS_BATCH * 8;
        for i in 0..n {
            fs::write(tmp.path().join(format!("{i}.png")), png(1, 1)).unwrap();
        }
        // 进度回调里睡一会儿再记录：没有锁时，先读到较小计数的线程会在这里被后到的线程超过，done 就会倒退
        let events = Mutex::new(Vec::<CatalogEvent>::new());
        let target = OpenTarget {
            root: tmp.path().to_path_buf(),
            recursive: false,
            focus_file: None,
        };
        run(
            1,
            &target,
            &Registry::default(),
            &AtomicBool::new(false),
            &|e| {
                if let CatalogEvent::MetaProgress {
                    done,
                    total,
                    finished: false,
                    ..
                } = &e
                {
                    // 计数越小睡得越久：没有锁时，后读到更大计数的线程会先记录
                    let steps = (total - done) / DIMS_BATCH;
                    std::thread::sleep(std::time::Duration::from_millis(3 * steps as u64));
                }
                events.lock().unwrap().push(e);
            },
        );
        let events = events.into_inner().unwrap();
        let finished: Vec<usize> = events
            .iter()
            .enumerate()
            .filter(|(_, e)| matches!(e, CatalogEvent::MetaProgress { finished: true, .. }))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(
            finished,
            vec![events.len() - 1],
            "finished 恰一条且是最后一个事件"
        );
        assert_eq!(
            events.last().unwrap(),
            &CatalogEvent::MetaProgress {
                generation: 1,
                done: n,
                total: n,
                finished: true
            }
        );
        let mut last = 0;
        let mut dims = 0;
        for e in &events {
            match e {
                CatalogEvent::MetaProgress {
                    done,
                    total,
                    finished,
                    ..
                } => {
                    assert_eq!(*total, n);
                    assert!(*done >= last, "done 单调不减");
                    last = *done;
                    if !finished {
                        assert!(*done <= n);
                    }
                }
                CatalogEvent::Dims { items, .. } => dims += items.len(),
                _ => {}
            }
        }
        assert_eq!(dims, n);
        assert!(
            events.iter().any(|e| matches!(
                e,
                CatalogEvent::MetaProgress {
                    finished: false,
                    ..
                }
            )),
            "整数倍时中途也应有进度"
        );
    }

    #[test]
    fn empty_dir_reports_finished_zero() {
        let tmp = tempfile::tempdir().unwrap();
        let (_, events) = collect(tmp.path());
        let done_at = events
            .iter()
            .position(|e| matches!(e, CatalogEvent::Done { .. }))
            .unwrap();
        assert_eq!(
            &events[done_at + 1..],
            &[CatalogEvent::MetaProgress {
                generation: 1,
                done: 0,
                total: 0,
                finished: true
            }]
        );
    }

    #[test]
    fn cancelled_run_never_reports_finished() {
        let tmp = tempfile::tempdir().unwrap();
        for i in 0..(DIMS_BATCH * 2) {
            fs::write(tmp.path().join(format!("{i}.png")), png(1, 1)).unwrap();
        }
        let cancel = AtomicBool::new(false);
        let events = Mutex::new(Vec::<CatalogEvent>::new());
        let target = OpenTarget {
            root: tmp.path().to_path_buf(),
            recursive: false,
            focus_file: None,
        };
        run(1, &target, &Registry::default(), &cancel, &|e| {
            if matches!(e, CatalogEvent::Dims { .. }) {
                cancel.store(true, Ordering::Relaxed);
            }
            events.lock().unwrap().push(e);
        });
        let events = events.into_inner().unwrap();
        assert!(
            events
                .iter()
                .any(|e| matches!(e, CatalogEvent::Dims { .. }))
        );
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, CatalogEvent::MetaProgress { finished: true, .. }))
        );
    }

    #[test]
    fn dims_carry_shot_time() {
        use crate::catalog::details::testimg::{V, jpeg_with_exif, tiff};
        let tmp = tempfile::tempdir().unwrap();
        let t = tiff(&[], &[(0x9003, V::Ascii("2026:11:03 14:05:09"))]);
        fs::write(tmp.path().join("a.jpg"), jpeg_with_exif(40, 20, &t)).unwrap();
        fs::write(tmp.path().join("junk.png"), "x").unwrap();
        let (registry, events) = collect(tmp.path());
        let mut items = vec![];
        for e in &events {
            if let CatalogEvent::Dims { items: i, .. } = e {
                items.extend(i.clone());
            }
        }
        assert_eq!(items.len(), 1, "读不出的垃圾文件不出现在 Dims 里");
        let d = &items[0];
        let abs = registry
            .path(crate::catalog::registry::FileId(d.id))
            .unwrap();
        assert_eq!(abs.file_name().unwrap(), "a.jpg");
        assert_eq!(
            (d.w, d.h, d.shot),
            (Some(40), Some(20), Some(1_793_714_709_000))
        );
        assert_eq!(
            events.last().unwrap(),
            &CatalogEvent::MetaProgress {
                generation: 1,
                done: 2,
                total: 2,
                finished: true
            },
            "垃圾文件也计入 done"
        );
    }

    #[test]
    fn begin_cancels_the_previous_session() {
        let s = Sessions::default();
        s.note(1);
        let (g1, c1) = s.begin(1).unwrap();
        s.note(2);
        let (g2, c2) = s.begin(2).unwrap();
        assert_eq!(g2, g1 + 1);
        assert!(c1.load(Ordering::Relaxed));
        assert!(!c2.load(Ordering::Relaxed));
    }

    #[test]
    fn codec_state_resets_on_open() {
        use glance_syscodec::Kind;
        // 用自己的一份状态，不碰进程内那一份（并行的测试也会动它）。
        let codecs: &'static CodecState = Box::leak(Box::new(CodecState::new()));
        codecs.record(Kind::Avif, true);
        codecs.record(Kind::Heif, false);
        let s = Sessions::with_codecs(codecs);
        s.note(1);
        s.begin(1).unwrap();
        assert_eq!(codecs.missing(Kind::Avif), None);
        assert_eq!(codecs.missing(Kind::Heif), None);
        // 被拒的 begin（序号过旧）不重置。
        codecs.record(Kind::Avif, true);
        s.note(3);
        assert!(s.begin(2).is_none());
        assert_eq!(codecs.missing(Kind::Avif), Some(true));
    }

    #[test]
    fn begin_rejects_an_older_sequence() {
        let s = Sessions::default();
        s.note(1);
        s.note(2);
        assert!(s.begin(1).is_none());
        let (g, _) = s.begin(2).unwrap();
        assert_eq!(g, 1);
    }

    #[test]
    fn rejected_begin_does_not_cancel_the_current_session() {
        let s = Sessions::default();
        s.note(5);
        let (_, cancel) = s.begin(5).unwrap();
        s.note(7);
        assert!(s.begin(6).is_none());
        assert!(!cancel.load(Ordering::Relaxed));
    }

    #[test]
    fn known_snapshot_follows_the_session_events() {
        use crate::catalog::events::RenamedItem;
        let s = Sessions::default();
        s.note(1);
        let (g, _) = s.begin(1).unwrap();
        let (tx, _rx) = std::sync::mpsc::channel();
        s.attach_scoped(g, PathBuf::from("/r"), false, tx);
        let sink = s.known_sink();
        let entry = |id, rel: &str| Entry {
            id,
            rel_path: rel.into(),
            size: 10,
            mtime_ms: 20,
            score: None,
            dup: None,
        };
        {
            let mut k = sink.lock().unwrap();
            k.apply(&CatalogEvent::Batch {
                generation: g,
                entries: vec![entry(1, "a.png"), entry(2, "b.png"), entry(3, "c.png")],
            });
            // 别的会话的事件不算。
            k.apply(&CatalogEvent::Batch {
                generation: g + 1,
                entries: vec![entry(9, "x.png")],
            });
            k.apply(&CatalogEvent::Dims {
                generation: g,
                items: vec![Dim {
                    id: 1,
                    w: Some(4),
                    h: Some(3),
                    shot: Some(7),
                }],
            });
            k.apply(&CatalogEvent::Removed {
                generation: g,
                ids: vec![2],
            });
            k.apply(&CatalogEvent::Renamed {
                generation: g,
                items: vec![RenamedItem {
                    id: 3,
                    rel_path: "d/c2.png".into(),
                }],
            });
        }
        let (root, recursive, mut items) = s.known_of(g).unwrap();
        assert_eq!((root, recursive), (PathBuf::from("/r"), false));
        items.sort_by_key(|x| x.0.0);
        let meta = EntryMeta {
            size: 10,
            mtime_ms: 20,
            w: 4,
            h: 3,
            shot_ms: Some(7),
        };
        assert_eq!(
            items,
            vec![
                (FileId(1), PathBuf::from("/r/a.png"), meta),
                (
                    FileId(3),
                    PathBuf::from("/r/d/c2.png"),
                    EntryMeta {
                        size: 10,
                        mtime_ms: 20,
                        ..Default::default()
                    }
                ),
            ]
        );
        assert!(s.known_of(g + 1).is_none());
        // 扫描没完成（还没收到 Done）：快照只是一部分。
        assert!(!sink.lock().unwrap().items_of(g).unwrap().complete);
        // 版本：本会话的事件（含 Done）让它变，别的不变。
        let v = s.known_head(g).unwrap().2;
        sink.lock().unwrap().apply(&CatalogEvent::Done {
            generation: g + 1,
            total: 0,
        });
        sink.lock().unwrap().apply(&CatalogEvent::Removed {
            generation: g + 1,
            ids: vec![1],
        });
        assert_eq!(s.known_head(g).unwrap().2, v);
        assert!(!sink.lock().unwrap().items_of(g).unwrap().complete);
        sink.lock().unwrap().apply(&CatalogEvent::Done {
            generation: g,
            total: 2,
        });
        assert!(sink.lock().unwrap().items_of(g).unwrap().complete);
        assert_eq!(s.known_head(g).unwrap().2, v + 1, "扫描完成要重新核对");
        sink.lock().unwrap().apply(&CatalogEvent::Removed {
            generation: g,
            ids: vec![1],
        });
        assert_eq!(s.known_head(g).unwrap().2, v + 2);
        assert_eq!(
            s.known_retain(g, vec![(FileId(1), 0), (FileId(3), 1), (FileId(8), 2)]),
            Some(vec![(FileId(3), 1)])
        );
        // 下一次打开清掉快照。
        s.note(2);
        let (g2, _) = s.begin(2).unwrap();
        assert!(s.known_of(g).is_none());
        let (tx, _rx) = std::sync::mpsc::channel();
        s.attach_scoped(g2, PathBuf::from("/q"), true, tx);
        assert_eq!(s.known_of(g2).unwrap().2.len(), 0);
        assert!(
            !sink.lock().unwrap().items_of(g2).unwrap().complete,
            "新会话从头扫"
        );
    }

    #[test]
    fn current_is_none_until_attached_and_after_the_next_begin() {
        use std::sync::mpsc::channel;
        let s = Sessions::default();
        assert_eq!(s.current(), None);
        s.note(1);
        let (g1, _) = s.begin(1).unwrap();
        assert_eq!(s.current(), None, "attach 之前没有当前会话");
        let (tx, _rx) = channel();
        s.attach(g1, PathBuf::from("/r"), tx.clone());
        assert_eq!(s.current(), Some((g1, PathBuf::from("/r"))));
        s.note(2);
        let (g2, _) = s.begin(2).unwrap();
        assert_eq!(s.current(), None, "下一次 begin 清掉上一次的会话");
        s.attach(g2, PathBuf::from("/r2"), tx);
        assert_eq!(s.current(), Some((g2, PathBuf::from("/r2"))));
    }

    #[test]
    fn contains_follows_root_and_recursion() {
        use std::sync::mpsc::channel;
        let s = Sessions::default();
        let root = PathBuf::from("/r");
        assert!(!s.contains(&root.join("a.png")), "没有会话");
        s.note(1);
        let (g1, _) = s.begin(1).unwrap();
        let (tx, _rx) = channel();
        s.attach_scoped(g1, root.clone(), false, tx.clone());
        assert!(s.contains(&root.join("a.png")));
        assert!(!s.contains(&root.join("sub/a.png")), "不含子目录");
        assert!(!s.contains(&root), "根本身不算");
        assert!(!s.contains(Path::new("/other/a.png")));
        assert!(!s.contains(Path::new("/r2/a.png")));
        s.note(2);
        let (g2, _) = s.begin(2).unwrap();
        s.attach_scoped(g2, root.clone(), true, tx);
        assert!(s.contains(&root.join("sub/a.png")));
        assert!(!s.contains(&root.join(".hidden/a.png")), "跳过的目录不算");
    }

    #[test]
    fn hint_before_attach_or_after_next_begin_is_dropped() {
        use crate::catalog::reconcile::FsHint;
        use crate::catalog::watch::SessionMsg;
        use std::sync::mpsc::channel;

        let hints = || vec![FsHint::Touched(PathBuf::from("/r/a.png"))];
        let received = |rx: &std::sync::mpsc::Receiver<SessionMsg>| {
            rx.try_iter()
                .filter(|m| matches!(m, SessionMsg::Hints(h) if *h == hints()))
                .count()
        };
        let s = Sessions::default();
        assert_eq!(s.root(), None);
        s.hint(hints()); // 没有会话：什么都不做

        s.note(1);
        let (g1, _) = s.begin(1).unwrap();
        let (tx, rx) = channel();
        s.hint(hints());
        assert_eq!(received(&rx), 0, "attach 之前的提示应丢弃");

        s.attach(g1, PathBuf::from("/r"), tx.clone());
        assert_eq!(s.root(), Some(PathBuf::from("/r")));
        s.hint(hints());
        assert_eq!(received(&rx), 1);

        s.note(2);
        let (g2, _) = s.begin(2).unwrap();
        assert_eq!(s.root(), None, "下一次 begin 清掉上一次的根目录");
        s.hint(hints());
        assert_eq!(received(&rx), 0, "下一次 begin 之后不再投给旧会话");

        // 过期的 attach 被忽略
        s.attach(g1, PathBuf::from("/old"), tx.clone());
        assert_eq!(s.root(), None);
        let (tx2, rx2) = channel();
        s.attach(g2, PathBuf::from("/r2"), tx2);
        s.hint(hints());
        assert_eq!(received(&rx), 0);
        assert_eq!(received(&rx2), 1);
        assert_eq!(s.root(), Some(PathBuf::from("/r2")));
    }

    #[test]
    fn virtual_search_session_has_no_real_root() {
        use crate::batch::plan::OutRoots;
        use std::sync::mpsc::channel;
        let s = Sessions::default();
        s.note(1);
        let (g1, _) = s.begin(1).unwrap();
        let (tx, _rx) = channel();
        s.attach_scoped(g1, PathBuf::from("/r"), true, tx.clone());
        assert_eq!(s.out_roots(), Some(OutRoots::Folder(PathBuf::from("/r"))));
        s.note(2);
        let (g2, _) = s.begin(2).unwrap();
        let libs = vec![PathBuf::from("/a/参考图"), PathBuf::from("/b/参考图")];
        s.attach_virtual(g2, libs.clone(), tx.clone());
        assert_eq!(s.current(), Some((g2, PathBuf::new())), "代号照常可比");
        assert_eq!(
            s.root(),
            None,
            "没有真实的根：新建子目录、设为素材库都不可用"
        );
        assert!(
            !s.contains(Path::new("/a/参考图/x.png")),
            "搜索会话恒不包含"
        );
        assert!(!s.contains(Path::new("x.png")));
        assert_eq!(s.out_roots(), Some(OutRoots::Libraries(libs)));
        assert!(s.known_head(g2).is_none(), "搜索会话不进“当前文件夹”的快照");
        // 过期的代号被忽略。
        s.attach_virtual(g1, vec![PathBuf::from("/x")], tx.clone());
        assert_eq!(s.current(), Some((g2, PathBuf::new())));
        // 下一次打开文件夹：回到普通会话。
        s.note(3);
        let (g3, _) = s.begin(3).unwrap();
        assert_eq!(s.out_roots(), None);
        s.attach_scoped(g3, PathBuf::from("/r"), true, tx);
        assert!(s.contains(Path::new("/r/a.png")));
        assert_eq!(s.out_roots(), Some(OutRoots::Folder(PathBuf::from("/r"))));
    }

    #[test]
    fn hint_is_also_forwarded_to_the_index_even_without_a_session() {
        use crate::catalog::reconcile::FsHint;
        let (h, cap) = crate::search::Handle::capture();
        let s = Sessions::default();
        let hints = vec![FsHint::Touched(PathBuf::from("/lib/a.png"))];
        s.hint(hints.clone()); // 还没接上索引：什么都不发
        assert!(cap.hints().is_empty());
        s.set_index(h);
        s.hint(hints.clone());
        assert_eq!(cap.hints(), vec![hints]);
    }
}
