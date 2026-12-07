//! 当前打开的目录与素材库（设计 6.2）：打开时核对并发全量 `annots`，之后把监听器的
//! 路径提示换成 `Change`（设计 7.2“外部的改动”）。

use super::follow::{self, Change};
use super::model::{LibraryId, Record};
use super::paths;
use super::recover::FileInfo;
use super::state::{LibState, Worker, key_path};
use super::types::*;
use crate::catalog::reconcile::FsHint;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

/// `p` 相对 `root` 的 `/` 分隔写法；`p` 就是 `root` 时为空串，不在里面为 `None`。
fn rel_of(root: &Path, p: &Path) -> Option<String> {
    if !paths::contains(root, p) {
        return None;
    }
    let mut parts = Vec::new();
    for c in p.components().skip(root.components().count()) {
        match c {
            Component::Normal(s) => parts.push(s.to_string_lossy().into_owned()),
            _ => return None,
        }
    }
    Some(parts.join("/"))
}

/// 会话里看得到的路径：在根之内；不含子目录时只算直接一层。
fn in_scope(root: &Path, recursive: bool, p: &Path) -> bool {
    paths::contains(root, p) && (recursive || p.parent().is_some_and(|d| d == root))
}

fn brief(id: u32, r: &Record) -> AnnotBrief {
    AnnotBrief {
        id,
        tags: r.tags.clone(),
        rating: r.rating,
        has_note: r.note.is_some(),
        has_source: r.source.is_some(),
    }
}

impl Worker {
    /// 与会话根有关的素材库（根在库里，或库在根里）。
    fn involved(&self, root: &Path) -> Vec<usize> {
        (0..self.libs.len())
            .filter(|&i| {
                let l = &self.libs[i].root;
                paths::contains(l, root) || paths::contains(root, l)
            })
            .collect()
    }

    /// `path` 在当前会话里：目录会话是根之下；搜索会话是会话涉及的某个库之下。
    pub(super) fn session_has(&self, root: &Path, path: &Path) -> bool {
        match &self.session_virtual {
            Some(libs) => libs.iter().any(|(id, _)| {
                self.idx(*id)
                    .is_some_and(|i| paths::contains(&self.libs[i].root, path))
            }),
            None => paths::contains(root, path),
        }
    }

    /// 当前会话的 `rootLibs`；登记、移除素材库后也要重发。搜索会话发开会话时定下的显示名。
    pub(super) fn emit_root_libs(&self) {
        let Some((generation, root)) = &self.session else {
            return;
        };
        if let Some(libs) = &self.session_virtual {
            self.emit(LibraryEvent::RootLibs {
                generation: *generation,
                items: libs
                    .iter()
                    .map(|(id, name)| RootLib {
                        id: id.0,
                        rel: name.clone(),
                    })
                    .collect(),
                inbox: false,
                inbox_rel: None,
            });
            return;
        }
        let items = self
            .libs
            .iter()
            .filter_map(|l| {
                let rel = if paths::contains(&l.root, root) {
                    String::new()
                } else {
                    rel_of(root, &l.root)?
                };
                Some(RootLib { id: l.id.0, rel })
            })
            .collect();
        let inbox = self.is_inbox_dir(root);
        let inbox_rel = self.inbox_dir().and_then(|(_, dir)| rel_of(root, &dir));
        self.emit(LibraryEvent::RootLibs {
            generation: *generation,
            items,
            inbox,
            inbox_rel,
        });
    }

    /// 新的打开已开始：记着的会话比它旧就作废（根不再算“正在看”）。
    pub fn session_closed(&mut self, generation: u32) {
        if self.session.as_ref().is_some_and(|(g, _)| *g < generation) {
            self.session = None;
            self.session_virtual = None;
        }
    }

    /// 搜索会话开始（设计 9.2）：记下会话（根为空路径）→ `rootLibs`（显示名）→ `files` 的全量 `annots`。
    /// 不核对、不计数、不动收集箱；比当前会话旧的丢弃。
    pub fn session_opened_virtual(
        &mut self,
        generation: u32,
        libs: Vec<(LibraryId, String)>,
        files: Vec<(u32, PathBuf)>,
    ) {
        if self.session.as_ref().is_some_and(|(g, _)| generation < *g) {
            return;
        }
        self.session = Some((generation, PathBuf::new()));
        self.session_recursive = true;
        self.session_virtual = Some(libs);
        self.emit_root_libs();
        let items = self.briefs_of(&files);
        self.emit(LibraryEvent::Annots { generation, items });
    }

    /// 搜索会话的结果新增了这些图：补发其中有标注的。
    pub fn annots_for(&mut self, generation: u32, files: &[(u32, PathBuf)]) {
        if self.session.as_ref().map(|(g, _)| *g) != Some(generation) {
            return;
        }
        let items = self.briefs_of(files);
        if !items.is_empty() {
            self.emit(LibraryEvent::Annots { generation, items });
        }
    }

    /// 这些图里在可读的库中有活记录的，各自的简要标注。
    fn briefs_of(&self, files: &[(u32, PathBuf)]) -> Vec<AnnotBrief> {
        files
            .iter()
            .filter_map(|(id, p)| {
                let (i, key) = follow::locate(&self.libs, p)?;
                if !self.readable(i) {
                    return None;
                }
                let rec = self.libs[i].items.get(&key).filter(|r| r.is_live())?;
                Some(brief(*id, rec))
            })
            .collect()
    }

    /// 全部素材库的编号、`uid` 与根目录（清单顺序）。
    pub fn session_libs(&self) -> Vec<LibraryRoot> {
        self.libs
            .iter()
            .zip(&self.meta)
            .map(|(l, m)| LibraryRoot {
                id: l.id,
                uid: m.uid.clone(),
                root: l.root.clone(),
            })
            .collect()
    }

    /// 目录扫描完成后（设计 6.2）：记下会话 → `rootLibs` → 核对涉及的库 → 计数 → 全量 `annots`。
    /// 比当前会话旧的打开（迟到的）丢弃。
    pub fn session_opened(
        &mut self,
        generation: u32,
        root: PathBuf,
        recursive: bool,
        known: Vec<(u32, PathBuf)>,
    ) {
        if self.session.as_ref().is_some_and(|(g, _)| generation < *g) {
            return;
        }
        self.session = Some((generation, root.clone()));
        self.session_recursive = recursive;
        self.session_virtual = None;
        self.emit_root_libs();
        // 打开的就是收集箱：新图看到了，蓝点清零（设计 8 节）。
        if self.is_inbox_dir(&root) {
            let before = self.inbox_unread();
            self.reset_inbox(before);
        }

        let mut list_changed = false;
        for i in self.involved(&root) {
            let lib_root = self.libs[i].root.clone();
            match self.meta[i].state {
                // 离线的库又在了：重新读入（读入时自己会核对）。根目录不在时不核对。
                LibState::Offline | LibState::Loading => {
                    if !lib_root.is_dir() {
                        continue;
                    }
                    self.open_lib(i);
                    list_changed = true;
                }
                LibState::Ready => {
                    let mine: Vec<&PathBuf> = known
                        .iter()
                        .map(|(_, p)| p)
                        .filter(|p| paths::contains(&lib_root, p))
                        .collect();
                    // 只在真有离开项时才调用：这时才逐个取大小与修改时间。
                    let mut list = || {
                        mine.iter()
                            .filter_map(|p| {
                                let rel = rel_of(&lib_root, p).filter(|r| !r.is_empty())?;
                                let st = crate::catalog::scan::stamp_of(p)?;
                                Some(FileInfo {
                                    rel,
                                    size: st.size,
                                    mtime_ms: st.mtime_ms,
                                })
                            })
                            .collect()
                    };
                    // 根目录不在：已改为离线并通知，不核对。
                    if self.check_lib_with(i, &mut list).is_none() {
                        continue;
                    }
                }
                LibState::ReadOnly => {}
            }
            // 会话列出了整个库时，顺便更新图片计数。
            if self.meta[i].state == LibState::Ready
                && recursive
                && paths::contains(&root, &lib_root)
            {
                let n = known
                    .iter()
                    .filter(|(_, p)| paths::contains(&lib_root, p))
                    .count() as u64;
                if self.meta[i].count != Some(n) {
                    self.meta[i].count = Some(n);
                    list_changed = true;
                }
            }
        }
        if list_changed {
            self.save_list();
            self.emit_libraries();
        }
        self.emit_full_annots(&known);
    }

    /// 当前会话里全部有标注的图；没有也发一条空的，表示这个会话的全量已到。
    fn emit_full_annots(&self, known: &[(u32, PathBuf)]) {
        let Some((generation, root)) = &self.session else {
            return;
        };
        let ids: HashMap<&Path, u32> = known.iter().map(|(id, p)| (p.as_path(), *id)).collect();
        let mut items = Vec::new();
        for i in self.involved(root) {
            if !self.readable(i) {
                continue;
            }
            let lib = &self.libs[i];
            for (key, rec) in lib.items.iter().filter(|(_, r)| r.is_live()) {
                let path = key_path(&lib.root, key);
                if !in_scope(root, self.session_recursive, &path) {
                    continue;
                }
                let id = match ids.get(path.as_path()) {
                    Some(id) => *id,
                    None if path.exists() => self.registry.register(&path).0,
                    None => continue,
                };
                items.push(brief(id, rec));
            }
        }
        self.emit(LibraryEvent::Annots {
            generation: *generation,
            items,
        });
    }

    /// 监听器转来的路径提示：自己 `stat` 后换成 `Change` 再跟随。
    /// 先看各库根目录还在不在：不在的转为离线，提示一律不展开到它的记录上
    /// （根目录被删、改名或网盘断开时，不能把整个库的标注都变成离开项）。
    pub fn hints(&mut self, hints: Vec<FsHint>) {
        self.offline_missing_roots();
        let changes = self.hint_changes(&hints);
        if !changes.is_empty() {
            self.notify(&changes);
        }
    }

    /// 就绪或只读、而根目录已不是目录的库改为离线，并通知前端。
    fn offline_missing_roots(&mut self) {
        let mut changed = false;
        for i in 0..self.libs.len() {
            if matches!(self.meta[i].state, LibState::Ready | LibState::ReadOnly)
                && !self.libs[i].root.is_dir()
            {
                self.set_state(i, LibState::Offline);
                changed = true;
            }
        }
        if changed {
            self.emit_libraries();
        }
    }

    fn live_at(&self, p: &Path) -> Option<&Record> {
        let (i, key) = follow::locate(&self.libs, p)?;
        self.libs[i].items.get(&key).filter(|r| r.is_live())
    }

    /// 可写库里 `dir` 之下（`direct` 为真时只看直接一层）有活记录的路径。
    /// 离线、只读的库不展开：它们的记录不能因为一条提示整批改动。
    fn live_under(&self, dir: &Path, direct: bool) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for l in self.libs.iter().filter(|l| l.writable) {
            let live = l.items.iter().filter(|(_, r)| r.is_live()).map(|(k, _)| k);
            if let Some(prefix) = rel_of(&l.root, dir) {
                // 目录在库里（或就是库根）。
                let prefix = if prefix.is_empty() {
                    prefix
                } else {
                    format!("{prefix}/")
                };
                for k in live {
                    if let Some(rest) = k.strip_prefix(&prefix)
                        && !(direct && rest.contains('/'))
                    {
                        out.push(key_path(&l.root, k));
                    }
                }
            } else if !direct && paths::contains(dir, &l.root) {
                // 库在目录里：整个库都在下面。
                out.extend(live.map(|k| key_path(&l.root, k)));
            }
        }
        out
    }

    /// 有没有能按内容认回的离开项（没有就不必为新出现的文件做任何事）。
    fn has_gone(&self) -> bool {
        self.libs.iter().any(|l| {
            l.writable
                && l.items
                    .values()
                    .any(|r| r.gone.is_some() && r.has_content() && r.fp.is_some())
        })
    }

    /// 库里新出现的目录（从库外移进来）：有可认回的离开项时列出其中的图（只读名字、大小与
    /// 修改时间），逐个报 Appeared，由 `follow::apply` 按内容认回。
    fn appeared_in(&self, dir: &Path, out: &mut Vec<Change>) {
        if follow::locate(&self.libs, dir).is_none_or(|(i, _)| !self.libs[i].writable)
            || !self.has_gone()
        {
            return;
        }
        crate::catalog::scan::scan(
            dir,
            true,
            &std::sync::atomic::AtomicBool::new(false),
            &mut |batch| {
                out.extend(batch.into_iter().map(|e| Change::Appeared {
                    path: e.path,
                    restored: false,
                }));
            },
        );
    }

    /// 活记录 `r` 的指纹与磁盘上 `p` 的大小或修改时间不同（没有指纹不算）。
    fn content_changed(r: &Record, p: &Path) -> bool {
        let Some(fp) = r.fp else { return false };
        crate::catalog::scan::stamp_of(p)
            .is_some_and(|st| st.size != fp.size || st.mtime_ms != fp.mtime_ms)
    }

    /// 设计 7.2：`Renamed` → Moved；`Touched` 看磁盘：有活记录而大小或修改时间与指纹不同 → Replaced，
    /// 没有活记录的图片 → Appeared，不存在 → Removed；`Listed(dir)` → 直接一层里不存在的 → Removed。
    /// 目录的改名与删除展开到其中的每条活记录（只限可写库）。不在素材库里的路径由 `follow::apply` 忽略。
    /// 只有“找不到”才算不存在；没有权限等其他错误不做任何事。
    fn hint_changes(&self, hints: &[FsHint]) -> Vec<Change> {
        let missing = |p: &Path| matches!(std::fs::metadata(p), Err(e) if e.kind() == std::io::ErrorKind::NotFound);
        let gone = |out: &mut Vec<Change>, ps: Vec<PathBuf>| {
            out.extend(
                ps.into_iter()
                    .filter(|p| missing(p))
                    .map(|path| Change::Removed { path }),
            );
        };
        let mut out = Vec::new();
        for h in hints {
            match h {
                FsHint::Renamed { from, to } if to.is_dir() => {
                    for p in self.live_under(from, false) {
                        if let Ok(rest) = p.strip_prefix(from) {
                            out.push(Change::Moved {
                                from: p.clone(),
                                to: to.join(rest),
                            });
                        }
                    }
                    // 从库外移进来的目录：里面的图按内容认回。
                    if follow::locate(&self.libs, from).is_none() {
                        self.appeared_in(to, &mut out);
                    }
                }
                FsHint::Renamed { from, to } => {
                    out.push(Change::Moved {
                        from: from.clone(),
                        to: to.clone(),
                    });
                    // 目标上已有标注（外部“安全保存”：临时文件改名盖过原图）：Moved 不动它，
                    // 内容变了就让指纹重算。
                    if let Some(r) = self.live_at(to)
                        && Self::content_changed(r, to)
                    {
                        out.push(Change::Replaced { path: to.clone() });
                    }
                }
                FsHint::Touched(p) => match std::fs::metadata(p) {
                    Ok(m) if m.is_file() => match self.live_at(p) {
                        Some(r) => {
                            if Self::content_changed(r, p) {
                                out.push(Change::Replaced { path: p.clone() });
                            }
                        }
                        None => {
                            if crate::catalog::scan::is_image_path(p)
                                && follow::locate(&self.libs, p).is_some()
                            {
                                out.push(Change::Appeared {
                                    path: p.clone(),
                                    restored: false,
                                });
                            }
                        }
                    },
                    Ok(_) => {
                        gone(&mut out, self.live_under(p, false));
                        self.appeared_in(p, &mut out);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        if self.live_at(p).is_some() {
                            out.push(Change::Removed { path: p.clone() });
                        }
                        gone(&mut out, self.live_under(p, false));
                    }
                    Err(_) => {}
                },
                FsHint::Listed(dir) => gone(&mut out, self.live_under(dir, true)),
            }
        }
        out
    }
}
