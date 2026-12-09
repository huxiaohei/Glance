//! 工作线程与命令、事件之间传递的类型（前端只见 `FileId`、`LibraryId` 与显示用的路径）。

use super::model::Source;
use serde::Serialize;
use std::path::PathBuf;

/// 命令层把 `Root` / `Dir{rel}` / `Path{path}` 都换成绝对路径再交进来。
#[derive(Clone, Debug)]
pub enum AddPath {
    Abs(PathBuf),
}

#[derive(Clone, Debug, PartialEq)]
pub enum EditOp {
    Tags {
        add: Vec<String>,
        remove: Vec<String>,
    },
    Rating(Option<u8>),
    Note(String),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditResult {
    pub snapshot: Option<u64>,
    pub done: u32,
    pub not_in_library: u32,
    pub read_only: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TagOpResult {
    pub snapshot: Option<u64>,
    pub done: u32,
    pub skipped: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryInfo {
    pub id: u32,
    pub name: String,
    /// 仅用于显示。
    pub path: String,
    pub count: Option<u64>,
    pub state: LibStateWire,
    pub is_default: bool,
    /// 缩略图缓存键（最多 4 个），首页卡片用。
    pub thumbs: Vec<String>,
    /// 只有默认库带：首页的收集箱行。
    pub inbox: Option<InboxInfo>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxInfo {
    /// 仅用于显示；打开收集箱走 `library_open_inbox`。
    pub path: String,
    /// 上次打开收集箱时的张数加之后收进来的；没打开过为 `None`。
    pub count: Option<u64>,
    pub thumbs: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LibStateWire {
    Loading,
    Ready,
    Offline,
    ReadOnly,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnnotFull {
    pub library: u32,
    pub tags: Vec<String>,
    pub rating: Option<u8>,
    pub note: Option<String>,
    pub source: Option<Source>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TagInfo {
    pub name: String,
    pub count: u32,
    pub depth: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum LibraryEvent {
    Libraries {
        items: Vec<LibraryInfo>,
    },
    RootLibs {
        generation: u32,
        items: Vec<RootLib>,
        /// 会话根就是默认库的收集箱文件夹。
        inbox: bool,
        /// 默认库的收集箱在会话根之下时的相对写法（`/` 连接）；根就是收集箱时为空串，不在根下为空。
        #[serde(skip_serializing_if = "Option::is_none")]
        inbox_rel: Option<String>,
    },
    Annots {
        generation: u32,
        items: Vec<AnnotBrief>,
    },
    AnnotsCleared {
        generation: u32,
        ids: Vec<u32>,
    },
    Tags,
    Notice {
        code: NoticeCode,
        library: u32,
    },
    /// 默认素材库收集箱里新到的图片数（侧栏蓝点）。
    Inbox {
        count: u32,
    },
}

/// 一个素材库的编号、`uid` 与根目录（按清单顺序交给搜索会话；只在后端之间传）。
#[derive(Clone, Debug, PartialEq)]
pub struct LibraryRoot {
    pub id: super::model::LibraryId,
    pub uid: String,
    pub root: PathBuf,
}

/// `rel` 相对会话根，`""` 表示整个根都在这个库里；搜索会话里是库的显示名。
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RootLib {
    pub id: u32,
    pub rel: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnnotBrief {
    pub id: u32,
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rating: Option<u8>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub has_note: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub has_source: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NoticeCode {
    Restored,
    Merged,
    ReadOnly,
    WriteFailed,
    InboxFailed,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_serialize_with_type_tag() {
        let ev = LibraryEvent::Annots {
            generation: 3,
            items: vec![AnnotBrief {
                id: 7,
                tags: vec!["a".into()],
                rating: None,
                has_note: false,
                has_source: true,
            }],
        };
        assert_eq!(
            serde_json::to_string(&ev).unwrap(),
            r#"{"type":"annots","generation":3,"items":[{"id":7,"tags":["a"],"hasSource":true}]}"#
        );
        let n = LibraryEvent::Notice {
            code: NoticeCode::WriteFailed,
            library: 2,
        };
        assert_eq!(
            serde_json::to_string(&n).unwrap(),
            r#"{"type":"notice","code":"writeFailed","library":2}"#
        );
        assert_eq!(
            serde_json::to_string(&LibraryEvent::Tags).unwrap(),
            r#"{"type":"tags"}"#
        );
        assert_eq!(
            serde_json::to_string(&LibraryEvent::Inbox { count: 2 }).unwrap(),
            r#"{"type":"inbox","count":2}"#
        );
    }
}
