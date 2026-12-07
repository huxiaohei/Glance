//! 打开目录时推给前端的事件与返回值。序列化形状是前后端的契约。

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: u32,
    /// 相对根目录，一律用 `/` 分隔。
    pub rel_path: String,
    pub size: u64,
    pub mtime_ms: i64,
    /// 搜索会话里的相关度（越大越相关）；目录会话没有。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<u32>,
    /// 查重结果里的组号（从 1 起）；别处没有。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dup: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Dim {
    pub id: u32,
    /// `w`、`h` 同有同无。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub w: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub h: Option<u32>,
    /// 拍摄时间，当地墙上时间按 UTC 折成的毫秒（见 `details::shot_ms`）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shot: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum CatalogEvent {
    Batch { generation: u32, entries: Vec<Entry> },
    Done { generation: u32, total: usize },
    /// 扫描到的文件夹（含空文件夹，不含根），相对根、`/` 连接；都排在 `Done` 之前。
    Dirs { generation: u32, dirs: Vec<String> },
    /// 监听发现文件夹增减，路径同 `Dirs`。
    DirsChanged { generation: u32, added: Vec<String>, removed: Vec<String> },
    Dims { generation: u32, items: Vec<Dim> },
    /// 补尺寸与拍摄时间的读取进度，最后一条 `finished` 为 true（搜索会话只发这一条）。
    MetaProgress { generation: u32, done: usize, total: usize, finished: bool },
    /// 文件从磁盘上消失（或移出了监听范围）。
    Removed { generation: u32, ids: Vec<u32> },
    /// 文件改名或移动，FileId 不变。
    Renamed { generation: u32, items: Vec<RenamedItem> },
    /// 目录监听启动失败或中途失效，网格不再自动跟随磁盘变化。
    WatchFailed { generation: u32 },
    /// 根目录本身已被移走或删除。每个会话至多一次，排在让条目消失的那批事件之后。
    RootGone { generation: u32 },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenamedItem {
    pub id: u32,
    /// 新的相对路径，一律用 `/` 分隔。
    pub rel_path: String,
}

/// 会话的种类：打开的文件夹，或按查询列出素材库里的图的搜索会话（虚拟根）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RootKind {
    Folder,
    Search,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RootInfo {
    pub generation: u32,
    pub kind: RootKind,
    /// 根目录绝对路径，仅用于显示和重新打开；搜索会话为空串。
    pub path: String,
    pub name: String,
    pub recursive: bool,
    /// 打开的是图片文件时，该图的 FileId。
    pub focus: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "code", rename_all = "camelCase")]
pub enum OpenError {
    NotFound,
    NotAnImage,
    Unreadable,
    /// 已有更新的打开请求，本次作废。
    Superseded,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_serialize_to_the_agreed_shape() {
        let e = CatalogEvent::Batch {
            generation: 3,
            entries: vec![Entry {
                id: 7,
                rel_path: "蜀国/赵云.png".into(),
                size: 12,
                mtime_ms: 1700000000000,
                score: None,
                dup: None,
            }],
        };
        assert_eq!(
            serde_json::to_string(&e).unwrap(),
            r#"{"type":"batch","generation":3,"entries":[{"id":7,"relPath":"蜀国/赵云.png","size":12,"mtimeMs":1700000000000}]}"#
        );
        let scored = Entry {
            id: 7,
            rel_path: "参考图/赵云.png".into(),
            size: 12,
            mtime_ms: 1,
            score: Some(8),
            dup: Some(3),
        };
        assert_eq!(
            serde_json::to_string(&scored).unwrap(),
            r#"{"id":7,"relPath":"参考图/赵云.png","size":12,"mtimeMs":1,"score":8,"dup":3}"#
        );
        assert_eq!(
            serde_json::to_string(&CatalogEvent::Done { generation: 3, total: 1 }).unwrap(),
            r#"{"type":"done","generation":3,"total":1}"#
        );
        assert_eq!(
            serde_json::to_string(&CatalogEvent::Dims {
                generation: 3,
                items: vec![Dim { id: 7, w: Some(4), h: Some(2), shot: None }]
            })
            .unwrap(),
            r#"{"type":"dims","generation":3,"items":[{"id":7,"w":4,"h":2}]}"#
        );
        assert_eq!(
            serde_json::to_string(&RootInfo {
                generation: 3,
                kind: RootKind::Folder,
                path: "/r".into(),
                name: "r".into(),
                recursive: true,
                focus: None,
            })
            .unwrap(),
            r#"{"generation":3,"kind":"folder","path":"/r","name":"r","recursive":true,"focus":null}"#
        );
        assert_eq!(
            serde_json::to_string(&RootInfo {
                generation: 4,
                kind: RootKind::Search,
                path: String::new(),
                name: "搜索结果".into(),
                recursive: true,
                focus: None,
            })
            .unwrap(),
            r#"{"generation":4,"kind":"search","path":"","name":"搜索结果","recursive":true,"focus":null}"#
        );
        assert_eq!(
            serde_json::to_string(&OpenError::NotAnImage).unwrap(),
            r#"{"code":"notAnImage"}"#
        );
        assert_eq!(
            serde_json::to_string(&OpenError::Superseded).unwrap(),
            r#"{"code":"superseded"}"#
        );
    }

    #[test]
    fn watch_events_serialize_to_the_agreed_shape() {
        assert_eq!(
            serde_json::to_string(&CatalogEvent::Removed {
                generation: 3,
                ids: vec![7, 8]
            })
            .unwrap(),
            r#"{"type":"removed","generation":3,"ids":[7,8]}"#
        );
        assert_eq!(
            serde_json::to_string(&CatalogEvent::Renamed {
                generation: 3,
                items: vec![RenamedItem {
                    id: 7,
                    rel_path: "蜀国/赵云.png".into()
                }]
            })
            .unwrap(),
            r#"{"type":"renamed","generation":3,"items":[{"id":7,"relPath":"蜀国/赵云.png"}]}"#
        );
        assert_eq!(
            serde_json::to_string(&CatalogEvent::WatchFailed { generation: 3 }).unwrap(),
            r#"{"type":"watchFailed","generation":3}"#
        );
        assert_eq!(
            serde_json::to_string(&CatalogEvent::RootGone { generation: 3 }).unwrap(),
            r#"{"type":"rootGone","generation":3}"#
        );
    }

    #[test]
    fn dim_omits_missing_fields() {
        let j = |d: Dim| serde_json::to_string(&d).unwrap();
        assert_eq!(
            j(Dim { id: 7, w: None, h: None, shot: Some(5) }),
            r#"{"id":7,"shot":5}"#
        );
        assert_eq!(
            j(Dim { id: 7, w: Some(4), h: Some(2), shot: None }),
            r#"{"id":7,"w":4,"h":2}"#
        );
    }

    #[test]
    fn meta_progress_serializes_to_the_agreed_shape() {
        let e = CatalogEvent::MetaProgress { generation: 1, done: 256, total: 1000, finished: false };
        assert_eq!(
            serde_json::to_string(&e).unwrap(),
            r#"{"type":"metaProgress","generation":1,"done":256,"total":1000,"finished":false}"#
        );
    }
}
