//! 撤销步骤与只记一步的撤销日志。

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use super::trash::TrashHandle;

/// 撤销一次操作时要执行的单个动作。
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Restore(TrashHandle),                    // 从废纸篓放回
    MoveBack { from: PathBuf, to: PathBuf }, // 把 from 移回 to（不覆盖）
    Trash(PathBuf),                          // 把新产生的文件移入废纸篓
    RemoveEmptyDir(PathBuf),                 // 目录为空才删，非空则跳过且不算失败
    Annot(u64),                              // 还原标注快照（编号由素材库工作线程保存）
    LibraryReAdd(u64),                       // 把快照里移除的素材库重新登记
    RemoveNewDir(PathBuf), // 撤销新建文件夹：空才删，非空报 NotEmpty，已不在算完成
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OpKind {
    Trash,
    Rename,
    Move,
    Copy,
    /// 编辑后保存（副本、覆盖或另存），整次一步撤销。
    Edit,
    /// 批量压缩 / 转格式，整批一步撤销。
    Batch,
    /// 粘贴剪贴板里的文件或图片，整次一步撤销。
    Paste,
    /// 标注改动（标签、星级、备注、标签改名与删除、移除素材库）。
    Annotate,
    /// 浏览器扩展收集的图片；同一批（group）里连续的图并成一步。
    Collect,
    /// 新建文件夹。
    Mkdir,
    /// 文件夹改名。
    RenameDir,
    /// 文件夹移进废纸篓。
    TrashDir,
}

pub struct UndoEntry {
    pub token: u64,
    pub kind: OpKind,
    pub steps: Vec<Step>,
    /// 仅收集一步有：所属的收集批，其他种类为 None。
    pub group: Option<String>,
}

/// 只保留最近一次操作的撤销日志。
/// 克隆出来的句柄共享同一份记录。
#[derive(Default, Clone)]
pub struct UndoLog {
    inner: Arc<Inner>,
}

#[derive(Default)]
struct Inner {
    entry: Mutex<Option<UndoEntry>>,
    last_token: AtomicU64,
}

impl UndoLog {
    /// steps 为空时不记录、也不动已有的记录，返回 None；否则替换已有记录，返回新 token。
    pub fn record(&self, kind: OpKind, steps: Vec<Step>) -> Option<u64> {
        if steps.is_empty() {
            return None;
        }
        let token = self.inner.last_token.fetch_add(1, Ordering::Relaxed) + 1;
        *self.lock() = Some(UndoEntry {
            token,
            kind,
            steps,
            group: None,
        });
        Some(token)
    }

    /// token 与当前记录一致时把 steps 追加进去并返回 true（“保留两者”与原操作算同一次）。
    pub fn extend(&self, token: u64, steps: Vec<Step>) -> bool {
        match self.lock().as_mut() {
            Some(entry) if entry.token == token => {
                entry.steps.extend(steps);
                true
            }
            _ => false,
        }
    }

    /// 同 `extend`，但只在当前记录的种类也是 `kind` 时追加。
    pub fn extend_kind(&self, token: u64, kind: OpKind, steps: Vec<Step>) -> bool {
        match self.lock().as_mut() {
            Some(entry) if entry.token == token && entry.kind == kind => {
                entry.steps.extend(steps);
                true
            }
            _ => false,
        }
    }

    /// 当前记录是不是这个 token、这种操作。
    pub fn is_current(&self, token: u64, kind: OpKind) -> bool {
        self.lock()
            .as_ref()
            .is_some_and(|e| e.token == token && e.kind == kind)
    }

    /// 当前记录是这个 token、这种操作时，返回它的步骤（副本）。
    pub fn current_steps(&self, token: u64, kind: OpKind) -> Option<Vec<Step>> {
        self.lock()
            .as_ref()
            .filter(|e| e.token == token && e.kind == kind)
            .map(|e| e.steps.clone())
    }

    /// 记一张收集来的图。当前一步正是同一批（group）的收集时追加并返回原号，
    /// 否则替换为新的一步、返回新号；整个判断在锁内完成。steps 为空返回 None。
    pub fn record_collect(&self, group: &str, steps: Vec<Step>) -> Option<u64> {
        if steps.is_empty() {
            return None;
        }
        let mut guard = self.lock();
        if let Some(entry) = guard.as_mut()
            && entry.kind == OpKind::Collect
            && entry.group.as_deref() == Some(group)
        {
            entry.steps.extend(steps);
            return Some(entry.token);
        }
        let token = self.inner.last_token.fetch_add(1, Ordering::Relaxed) + 1;
        *guard = Some(UndoEntry {
            token,
            kind: OpKind::Collect,
            steps,
            group: Some(group.to_string()),
        });
        Some(token)
    }

    /// 号与当前记录相同才取走。
    pub fn take_if(&self, token: u64) -> Option<UndoEntry> {
        let mut guard = self.lock();
        if guard.as_ref().is_some_and(|e| e.token == token) {
            guard.take()
        } else {
            None
        }
    }

    /// 日志里是否没有任何可撤销的记录。
    pub fn is_empty(&self) -> bool {
        self.lock().is_none()
    }

    pub fn take(&self) -> Option<UndoEntry> {
        self.lock().take()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<UndoEntry>> {
        // 锁内只做赋值，不会在持锁时 panic 留下半截状态。
        self.inner.entry.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trash_step(name: &str) -> Step {
        Step::Trash(PathBuf::from(name))
    }

    #[test]
    fn undo_log_keeps_only_the_latest_and_extends_by_token() {
        let log = UndoLog::default();
        let first = log.record(OpKind::Copy, vec![trash_step("a")]).unwrap();
        let second = log.record(OpKind::Move, vec![trash_step("b")]).unwrap();
        assert_ne!(first, second);

        assert!(!log.extend(first, vec![trash_step("stale")]));
        assert!(log.extend(second, vec![trash_step("c")]));
        // 空 steps 不覆盖已有记录。
        assert_eq!(log.record(OpKind::Rename, Vec::new()), None);

        let entry = log.take().unwrap();
        assert_eq!(entry.token, second);
        assert_eq!(entry.kind, OpKind::Move);
        assert_eq!(entry.steps, vec![trash_step("b"), trash_step("c")]);
        assert!(log.take().is_none());
        assert!(!log.extend(second, vec![trash_step("d")]));
    }

    #[test]
    fn collect_same_group_extends() {
        let log = UndoLog::default();
        let a = log.record_collect("g", vec![trash_step("a")]).unwrap();
        let b = log.record_collect("g", vec![trash_step("b")]).unwrap();
        assert_eq!(a, b);
        let e = log.take().unwrap();
        assert_eq!(e.kind, OpKind::Collect);
        assert_eq!(e.steps.len(), 2);
    }

    #[test]
    fn collect_other_group_replaces() {
        let log = UndoLog::default();
        let a = log.record_collect("g", vec![trash_step("a")]).unwrap();
        let b = log.record_collect("h", vec![trash_step("b")]).unwrap();
        assert_ne!(a, b);
        assert_eq!(log.take().unwrap().steps, vec![trash_step("b")]);
    }

    #[test]
    fn collect_after_user_op_replaces_it() {
        let log = UndoLog::default();
        log.record(OpKind::Trash, vec![trash_step("x")]);
        log.record_collect("g", vec![trash_step("a")]).unwrap();
        assert_eq!(log.take().unwrap().kind, OpKind::Collect);
    }

    #[test]
    fn user_op_between_collects_not_merged() {
        let log = UndoLog::default();
        log.record_collect("g", vec![trash_step("a")]).unwrap();
        log.record(OpKind::Move, vec![trash_step("m")]).unwrap();
        log.record_collect("g", vec![trash_step("b")]).unwrap();
        let e = log.take().unwrap();
        assert_eq!(e.kind, OpKind::Collect);
        assert_eq!(e.steps, vec![trash_step("b")]);
    }

    #[test]
    fn take_if_wrong_token_keeps_entry() {
        let log = UndoLog::default();
        let t = log.record(OpKind::Copy, vec![trash_step("a")]).unwrap();
        assert!(log.take_if(t + 1).is_none());
        assert!(log.take_if(t).is_some());
        assert!(log.take().is_none());
    }

    #[test]
    fn clone_shares_state() {
        let log = UndoLog::default();
        let other = log.clone();
        log.record(OpKind::Copy, vec![trash_step("a")]);
        assert!(other.take().is_some());
        assert!(log.take().is_none());
    }
}
