//! 素材库与标注的 Tauri 命令（设计第 9 节）。只收 `FileId` / `LibraryId` / 标签文字；
//! 登记时的 `Path { path }` 来自系统对话框。全部在阻塞线程里等工作线程回信。

use super::model::LibraryId;
use super::paths::LibError;
use super::types::*;
use super::worker::Handle;
use crate::catalog::registry::FileId;
use crate::catalog::session::Sessions;
use crate::fileops::undo::{OpKind, Step, UndoLog};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tauri::State;

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AddTarget {
    Root,
    Dir { rel: String },
    Path { path: String },
}

/// 结果字段之外带上撤销号。
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WithToken<T: Serialize> {
    pub token: Option<u64>,
    #[serde(flatten)]
    pub result: T,
}

fn resolve_target(sessions: &Sessions, target: AddTarget) -> Result<PathBuf, LibError> {
    match target {
        AddTarget::Root => sessions.root().ok_or(LibError::NotFound),
        AddTarget::Dir { rel } => {
            let root = sessions.root().ok_or(LibError::NotFound)?;
            crate::fileops::commands::resolve_rel_dir(&root, &rel).map_err(|_| LibError::NotFound)
        }
        AddTarget::Path { path } => {
            let p = PathBuf::from(path);
            if p.is_absolute() {
                Ok(p)
            } else {
                Err(LibError::NotFound)
            }
        }
    }
}

/// 把快照记进撤销日志。`extend` 仍是当前的标注记录时追加到那一条（那一条已含这份快照时不重复追加）；
/// 这次没有改动而 `extend` 仍是当前的标注记录时沿用它（加标签弹层合成一步撤销靠它）。
pub(crate) fn remember(undo: &UndoLog, snapshot: Option<u64>, extend: Option<u64>) -> Option<u64> {
    let Some(n) = snapshot else {
        return extend.filter(|t| undo.is_current(*t, OpKind::Annotate));
    };
    if let Some(token) = extend
        && undo
            .current_steps(token, OpKind::Annotate)
            .is_some_and(|steps| steps.contains(&Step::Annot(n)))
    {
        return Some(token);
    }
    if let Some(token) = extend
        && undo.extend_kind(token, OpKind::Annotate, vec![Step::Annot(n)])
    {
        return Some(token);
    }
    undo.record(OpKind::Annotate, vec![Step::Annot(n)])
}

#[tauri::command(async)]
pub fn library_list(library: State<'_, Handle>) -> Vec<LibraryInfo> {
    library.list()
}

#[tauri::command(async)]
pub fn library_add(
    target: AddTarget,
    library: State<'_, Handle>,
    sessions: State<'_, Sessions>,
) -> Result<LibraryInfo, LibError> {
    let path = resolve_target(&sessions, target)?;
    library.add(AddPath::Abs(path))
}

#[tauri::command(async)]
pub fn library_remove(
    id: u32,
    library: State<'_, Handle>,
    undo: State<'_, UndoLog>,
) -> Option<u64> {
    let n = library.remove(LibraryId(id))?;
    undo.record(
        OpKind::Annotate,
        vec![Step::Annot(n), Step::LibraryReAdd(n)],
    )
}

#[tauri::command(async)]
pub fn library_set_default(id: u32, library: State<'_, Handle>) {
    library.set_default(LibraryId(id));
}

#[tauri::command(async)]
pub fn library_inbox(library: State<'_, Handle>) -> String {
    library.inbox()
}

#[tauri::command(async)]
pub fn library_set_inbox(name: String, library: State<'_, Handle>) -> Result<String, LibError> {
    library.set_inbox(name)
}

#[tauri::command(async)]
pub fn annot_get(id: u32, library: State<'_, Handle>) -> Option<AnnotFull> {
    library.get(FileId(id))
}

#[tauri::command(async)]
pub fn annot_tags(
    ids: Vec<u32>,
    add: Vec<String>,
    remove: Vec<String>,
    extend: Option<u64>,
    library: State<'_, Handle>,
    undo: State<'_, UndoLog>,
) -> WithToken<EditResult> {
    tags_with(&library, &undo, ids, add, remove, extend)
}

/// `annot_tags` 的主体（不依赖 Tauri 状态，测试直接调）。
fn tags_with(
    library: &Handle,
    undo: &UndoLog,
    ids: Vec<u32>,
    add: Vec<String>,
    remove: Vec<String>,
    extend: Option<u64>,
) -> WithToken<EditResult> {
    let ids = ids.into_iter().map(FileId).collect();
    // 接在弹层的撤销记录上时，这次的旧值并进那条记录的快照：一条记录只对应一份快照，
    // 改动再多也不会因为快照只留 4 份而撤销不全。
    let into = extend
        .and_then(|t| undo.current_steps(t, OpKind::Annotate))
        .and_then(|steps| match steps.as_slice() {
            [Step::Annot(n)] => Some(*n),
            _ => None,
        });
    let result = library.edit_into(ids, EditOp::Tags { add, remove }, into);
    let token = remember(undo, result.snapshot, extend);
    WithToken { token, result }
}

#[tauri::command(async)]
pub fn annot_rating(
    ids: Vec<u32>,
    rating: Option<u8>,
    library: State<'_, Handle>,
    undo: State<'_, UndoLog>,
) -> WithToken<EditResult> {
    let ids = ids.into_iter().map(FileId).collect();
    let result = library.edit(ids, EditOp::Rating(rating));
    let token = remember(&undo, result.snapshot, None);
    WithToken { token, result }
}

#[tauri::command(async)]
pub fn annot_note(
    id: u32,
    note: String,
    library: State<'_, Handle>,
    undo: State<'_, UndoLog>,
) -> WithToken<EditResult> {
    let result = library.edit(vec![FileId(id)], EditOp::Note(note));
    let token = remember(&undo, result.snapshot, None);
    WithToken { token, result }
}

#[tauri::command(async)]
pub fn tags_list(library: Option<u32>, handle: State<'_, Handle>) -> Vec<TagInfo> {
    handle.tags(library.map(LibraryId))
}

#[tauri::command(async)]
pub fn tag_rename(
    from: String,
    to: String,
    library: State<'_, Handle>,
    undo: State<'_, UndoLog>,
) -> WithToken<TagOpResult> {
    let result = library.tag_rename(from, to);
    let token = remember(&undo, result.snapshot, None);
    WithToken { token, result }
}

#[tauri::command(async)]
pub fn tag_delete(
    name: String,
    library: State<'_, Handle>,
    undo: State<'_, UndoLog>,
) -> WithToken<TagOpResult> {
    let result = library.tag_delete(name);
    let token = remember(&undo, result.snapshot, None);
    WithToken { token, result }
}

#[tauri::command(async)]
pub fn library_poke(library: State<'_, Handle>) {
    library.poke();
}

/// 只接受带主机名的 http / https 网址。
fn checked_page(page: &str) -> Result<tauri::Url, ()> {
    let url = tauri::Url::parse(page.trim()).map_err(|_| ())?;
    let ok =
        matches!(url.scheme(), "http" | "https") && url.host_str().is_some_and(|h| !h.is_empty());
    if ok { Ok(url) } else { Err(()) }
}

/// 从标注里取来源页面，检查通过才交给 `open`。前端传不进网址。
fn open_source_with(
    library: &Handle,
    id: FileId,
    open: &mut dyn FnMut(&str) -> Result<(), ()>,
) -> Result<(), ()> {
    let page = library.get(id).and_then(|a| a.source).ok_or(())?.page;
    let url = checked_page(&page)?;
    open(url.as_str())
}

/// 打开了返回真；没有来源、网址不是 http / https 或系统打不开时返回假。
#[tauri::command(async)]
pub fn annot_open_source(id: u32, app: tauri::AppHandle, library: State<'_, Handle>) -> bool {
    use tauri_plugin_opener::OpenerExt;
    open_source_with(&library, FileId(id), &mut |url| {
        app.opener().open_url(url, None::<&str>).map_err(|_| ())
    })
    .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::worker::testkit::Fx;

    #[test]
    fn checked_page_accepts_only_http_and_https() {
        assert!(checked_page("https://example.com/a?b=1").is_ok());
        assert!(checked_page("HTTP://example.com").is_ok());
        for bad in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "ftp://example.com",
            "mailto:a@b.c",
            "http://",
            "/etc/passwd",
            "",
        ] {
            assert!(checked_page(bad).is_err(), "{bad}");
        }
    }

    fn with_source(page: &str) -> (Fx, FileId) {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let id = fx.img("lib/a.png", b"a");
        let json = format!(
            r#"{{"format":1,"uid":"u1","items":{{"a.png":{{"t":1,"source":{{"page":"{page}","title":"t","image":"i","collectedMs":1}}}}}}}}"#
        );
        std::fs::create_dir_all(lib.join(".glance")).unwrap();
        std::fs::write(lib.join(".glance/annotations.json"), json).unwrap();
        fx.h.add(AddPath::Abs(lib)).unwrap();
        (fx, id)
    }

    #[test]
    fn open_source_rejects_non_http() {
        let (fx, id) = with_source("file:///etc/passwd");
        let mut called = Vec::new();
        let r = open_source_with(&fx.h, id, &mut |u| {
            called.push(u.to_string());
            Ok(())
        });
        assert!(r.is_err());
        assert!(called.is_empty());
    }

    #[test]
    fn open_source_passes_http_page() {
        let (fx, id) = with_source("https://example.com/p");
        let mut called = Vec::new();
        let r = open_source_with(&fx.h, id, &mut |u| {
            called.push(u.to_string());
            Ok(())
        });
        assert!(r.is_ok());
        assert_eq!(called, vec!["https://example.com/p"]);
    }

    #[test]
    fn remember_keeps_current_token_for_noop_and_only_extends_annotate() {
        let undo = UndoLog::default();
        let t1 = remember(&undo, Some(1), None).unwrap();
        // 没有改动、extend 仍是当前记录：沿用它。
        assert_eq!(remember(&undo, None, Some(t1)), Some(t1));
        // 当前记录不是标注：不追加，另记一条。
        let fs_token = undo
            .record(OpKind::Move, vec![Step::Trash("a".into())])
            .unwrap();
        assert_eq!(remember(&undo, None, Some(fs_token)), None);
        let t2 = remember(&undo, Some(2), Some(fs_token)).unwrap();
        assert_ne!(t2, fs_token);
        let e = undo.take().unwrap();
        assert_eq!((e.kind, e.steps), (OpKind::Annotate, vec![Step::Annot(2)]));
    }

    /// 按 `run_undo` 的做法倒序还原当前记录里的快照。
    fn undo_now(fx: &Fx, undo: &UndoLog) {
        let e = undo.take().unwrap();
        for s in e.steps.iter().rev() {
            if let Step::Annot(n) = s {
                fx.h.undo_annot(*n).unwrap();
            }
        }
    }

    #[test]
    fn popover_with_many_edits_undoes_to_state_before_opening() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let id = fx.img("lib/a.png", b"a");
        fx.h.add(AddPath::Abs(lib)).unwrap();
        let undo = UndoLog::default();
        let t = |add: &[&str], remove: &[&str], extend| {
            let v = |x: &[&str]| x.iter().map(|s| s.to_string()).collect();
            tags_with(&fx.h, &undo, vec![id.0], v(add), v(remove), extend).token
        };
        t(&["底"], &[], None);
        // 弹层：连续 6 次改动，后几次接在第一次的撤销记录上。
        let mut token = t(&["t0"], &[], None);
        for i in 1..6 {
            let name = format!("t{i}");
            let next = t(&[&name], &["底"][..(i % 2)], token);
            assert_eq!(next, token);
            token = next;
        }
        // 没有改动、extend 仍是当前记录：沿用同一个号。
        assert_eq!(t(&["t5"], &[], token), token);
        undo_now(&fx, &undo);
        assert_eq!(fx.tags_of(id), vec!["底"]);
    }

    #[test]
    fn remember_extends_live_token_and_records_fresh_otherwise() {
        let undo = UndoLog::default();
        assert_eq!(remember(&undo, None, None), None);
        let t1 = remember(&undo, Some(1), None).unwrap();
        assert_eq!(remember(&undo, Some(2), Some(t1)), Some(t1));
        let t2 = remember(&undo, Some(3), Some(999)).unwrap();
        assert_ne!(t1, t2);
        let e = undo.take().unwrap();
        assert_eq!(e.kind, OpKind::Annotate);
        assert_eq!(e.steps, vec![Step::Annot(3)]);
    }
}
