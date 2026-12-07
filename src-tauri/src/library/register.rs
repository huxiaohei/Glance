//! 工作线程里的登记、移除、设为默认与收集箱（设计 5.1、第 9 节）。

use super::list::ListEntry;
use super::model::{Items, LibraryId, Record};
use super::paths::{self, LibError};
use super::state::{GLANCE_DIR, LibState, Removed, SNAPSHOTS, Snap, Worker, key_path};
use super::store::{self, Doc, Loaded};
use super::types::*;
use crate::search::mirror::Mirror;
use std::path::PathBuf;

impl Worker {
    pub(super) fn inbox_name(&mut self) -> String {
        if self.list.inbox.is_empty() {
            self.list.inbox = if self.lang_is_zh {
                "收集箱"
            } else {
                "Inbox"
            }
            .into();
            self.save_list();
        }
        self.list.inbox.clone()
    }

    /// 当前的收集箱名字；还没定过时按界面语言给默认名（不写盘）。
    pub fn inbox(&self) -> String {
        if !self.list.inbox.is_empty() {
            return self.list.inbox.clone();
        }
        if self.lang_is_zh {
            "收集箱"
        } else {
            "Inbox"
        }
        .into()
    }

    /// 改收集箱名字（去掉首尾空白后校验）。不改名旧文件夹，也不立刻建新的，
    /// 下次需要时按新名字建（设计 5.1）。
    pub fn set_inbox(&mut self, name: &str) -> Result<String, LibError> {
        let name = name.trim();
        if !paths::valid_inbox_name(name) {
            return Err(LibError::InvalidName);
        }
        let before = self.inbox_unread();
        let renamed = self.inbox() != name;
        self.list.inbox = name.to_string();
        self.save_list();
        if renamed {
            // 改名后旧文件夹不再是收集箱：计数清零。
            self.reset_inbox(before);
            self.emit_root_libs();
        }
        Ok(self.list.inbox.clone())
    }

    /// 在默认素材库根目录下建收集箱；建不出来只提示。
    fn ensure_inbox(&mut self) {
        let Some(uid) = self.list.default.clone() else {
            return;
        };
        let Some(i) = self.meta.iter().position(|m| m.uid == uid) else {
            return;
        };
        if self.meta[i].state != LibState::Ready {
            return;
        }
        let name = self.inbox_name();
        if paths::ensure_inbox(&self.libs[i].root, &name).is_err() {
            self.notice(NoticeCode::InboxFailed, i);
        }
    }

    pub fn add(&mut self, path: PathBuf) -> Result<LibraryInfo, LibError> {
        let root = paths::norm(&path)?;
        if !root.is_dir() {
            return Err(LibError::NotFound);
        }
        let existing: Vec<PathBuf> = self.libs.iter().map(|l| l.root.clone()).collect();
        let forbidden = self.forbidden().clone();
        paths::check_new(&root, &existing, &forbidden)?;

        let dir = root.join(GLANCE_DIR);
        // 文件里的 uid 缺失或读不出时换新号，下次写盘时写进文件。
        let mut renumber = false;
        let mut uid = match store::load(&dir) {
            Loaded::Ok(d, _) | Loaded::ReadOnly(d, _) | Loaded::Restored { doc: d, .. }
                if !d.uid.is_empty() =>
            {
                d.uid
            }
            Loaded::Fresh => {
                // 立刻写一份空文件：确认写得进去，并把 uid 留在库里，下次登记时认得出。
                let uid = store::new_uid(&root);
                let doc = Doc {
                    format: store::FORMAT,
                    uid: uid.clone(),
                    items: Items::new(),
                };
                store::save(&dir, &doc).map_err(|_| LibError::NotWritable)?;
                uid
            }
            _ => {
                renumber = true;
                store::new_uid(&root)
            }
        };

        // 同一个素材库换了路径（离线的那个）：改指新路径，沿用原来的号。
        if let Some(j) = self.meta.iter().position(|m| m.uid == uid) {
            if self.meta[j].state == LibState::Offline {
                self.libs[j].root = root;
                self.save_list();
                self.open_lib(j);
                self.spawn_count(j);
                self.emit_libraries();
                self.emit_root_libs();
                return Ok(self.info(j));
            }
            // 复制出来的同 uid 库：给新的一个换号。
            uid = store::new_uid(&root);
            renumber = true;
        }

        let first = !self
            .list
            .default
            .as_ref()
            .is_some_and(|d| self.meta.iter().any(|m| &m.uid == d));
        let i = self.push_lib(root, uid.clone(), None, Items::new());
        self.open_lib(i);
        if renumber {
            self.meta[i].uid = uid.clone();
            self.meta[i].dirty = true;
        }
        if first {
            self.list.default = Some(uid);
        }
        self.save_list();
        if first {
            self.ensure_inbox();
        }
        self.spawn_count(i);
        self.emit_libraries();
        self.emit_root_libs();
        Ok(self.info(i))
    }

    pub fn set_default(&mut self, id: LibraryId) {
        let Some(i) = self.idx(id) else { return };
        let before = self.inbox_unread();
        let changed = self.list.default.as_deref() != Some(self.meta[i].uid.as_str());
        self.list.default = Some(self.meta[i].uid.clone());
        self.save_list();
        if changed {
            self.reset_inbox(before);
        }
        self.ensure_inbox();
        self.emit_libraries();
        self.emit_root_libs();
    }

    pub(super) fn push_snap(
        &mut self,
        records: Vec<(LibraryId, String, Option<Record>)>,
        removed: Option<Removed>,
    ) -> u64 {
        self.next_snap += 1;
        self.snaps.push_back(Snap {
            n: self.next_snap,
            records,
            removed,
        });
        while self.snaps.len() > SNAPSHOTS {
            self.snaps.pop_front();
        }
        self.next_snap
    }

    pub fn remove(&mut self, id: LibraryId) -> Option<u64> {
        let i = self.idx(id)?;
        // 有没写出的改动：先写；写不出（离线、只读或写失败）就不移除，免得改动静默丢掉。
        if self.meta[i].dirty {
            if self.meta[i].state != LibState::Ready {
                return None;
            }
            self.write_one(i);
            if self.meta[i].dirty {
                return None;
            }
        }
        let live: Vec<(LibraryId, String)> = self.libs[i]
            .items
            .iter()
            .filter(|(_, r)| r.is_live())
            .map(|(k, _)| (id, k.clone()))
            .collect();
        // 先把会话里的图标成已清除，再真正移除（emit_annots 要按库号找根目录）。
        let paths: Vec<PathBuf> = live
            .iter()
            .map(|(_, k)| key_path(&self.libs[i].root, k))
            .collect();
        let entry = ListEntry {
            path: self.libs[i].root.to_string_lossy().into_owned(),
            uid: self.meta[i].uid.clone(),
            count: self.meta[i].count,
            thumbs: self.meta[i].thumbs.clone(),
        };
        let entry_uid = entry.uid.clone();
        let was_default = self.list.default.as_deref() == Some(entry.uid.as_str());
        let unread = self.inbox_unread();
        self.libs.remove(i);
        self.meta.remove(i);
        self.fp_queue.retain(|(l, _)| *l != id);
        self.fp_set.retain(|(l, _)| *l != id);
        if was_default {
            self.list.default = self.meta.first().map(|m| m.uid.clone());
            // 默认库换了：原来的收集箱计数作废。
            self.reset_inbox(unread);
        }
        self.save_list();
        let n = self.push_snap(Vec::new(), Some(Removed { entry, was_default }));
        let gone_uid = entry_uid;
        self.emit_libraries();
        if let Some(search) = &self.search {
            search.mirror(Mirror::LibGone { uid: gone_uid });
        }
        self.emit_root_libs();
        self.emit_cleared_paths(&paths);
        if !live.is_empty() {
            self.emit(LibraryEvent::Tags);
        }
        Some(n)
    }

    fn emit_cleared_paths(&self, paths: &[PathBuf]) {
        let Some((generation, root)) = &self.session else {
            return;
        };
        let ids: Vec<u32> = paths
            .iter()
            .filter(|p| self.session_has(root, p) && p.exists())
            .map(|p| self.registry.register(p).0)
            .collect();
        if !ids.is_empty() {
            self.emit(LibraryEvent::AnnotsCleared {
                generation: *generation,
                ids,
            });
        }
    }

    pub fn re_add(&mut self, n: u64) -> bool {
        let Some(snap) = self.snaps.iter().find(|s| s.n == n) else {
            return false;
        };
        let Some(Removed { entry, was_default }) = &snap.removed else {
            return false;
        };
        let (entry, was_default) = (entry.clone(), *was_default);
        let root = PathBuf::from(&entry.path);
        // 移除之后又登记了与它重叠的库（或同一个库）：不能再登记回来，算撤销失败。
        let existing: Vec<PathBuf> = self.libs.iter().map(|l| l.root.clone()).collect();
        let forbidden = self.forbidden().clone();
        if paths::check_new(&root, &existing, &forbidden).is_err()
            || self.meta.iter().any(|m| m.uid == entry.uid)
        {
            return false;
        }
        let i = self.push_lib(root, entry.uid.clone(), entry.count, Items::new());
        self.meta[i].thumbs = entry.thumbs.clone();
        if was_default {
            self.list.default = Some(entry.uid);
        }
        self.open_lib(i);
        self.save_list();
        self.emit_libraries();
        self.emit_root_libs();
        let live: Vec<(LibraryId, String)> = self.libs[i]
            .items
            .iter()
            .filter(|(_, r)| r.is_live())
            .map(|(k, _)| (self.libs[i].id, k.clone()))
            .collect();
        self.emit_annots(&live);
        if !live.is_empty() {
            self.emit(LibraryEvent::Tags);
        }
        true
    }
}
