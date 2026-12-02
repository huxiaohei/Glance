//! 发给前端的 `search` 事件（全局，不带 `generation`，前端按需刷新）。

use super::query::SearchQuery;
use serde::Serialize;

/// 事件名。
pub const EVENT: &str = "search";

/// 索引的概况：设置里“索引”一组显示。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexStatus {
    /// 在线根里已建完（特征齐全或读不出）的张数。
    pub indexed: u32,
    /// 在线根里的总张数。
    pub total: u32,
    /// 索引目录里文件的总字节数。
    pub bytes: u64,
    /// 无法自动更新（监听失败）的素材库数。
    pub unwatched: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartCount {
    pub id: u32,
    pub count: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartFolder {
    pub id: u32,
    pub name: String,
    pub query: SearchQuery,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SearchEvent {
    /// 建索引进度；建完发一条 `done == total`。
    Progress {
        done: u32,
        total: u32,
    },
    /// 这些根（索引线程里的根序号）的记录或标注变了。
    Changed {
        roots: Vec<u32>,
    },
    SessionCounts {
        generation: u32,
        pending: u32,
        offline: u32,
    },
    SmartCounts {
        items: Vec<SmartCount>,
    },
    SmartFolders {
        items: Vec<SmartFolder>,
    },
    DupProgress {
        done: u32,
        total: u32,
    },
    IndexState(IndexStatus),
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn wire_shape() {
        let v = serde_json::to_value(SearchEvent::Progress { done: 1, total: 2 }).unwrap();
        assert_eq!(v, json!({"type": "progress", "done": 1, "total": 2}));
        let v = serde_json::to_value(SearchEvent::IndexState(IndexStatus {
            indexed: 1,
            total: 2,
            bytes: 3,
            unwatched: 0,
        }))
        .unwrap();
        assert_eq!(
            v,
            json!({"type": "indexState", "indexed": 1, "total": 2, "bytes": 3, "unwatched": 0})
        );
        let v = serde_json::to_value(SearchEvent::Changed { roots: vec![0, 2] }).unwrap();
        assert_eq!(v, json!({"type": "changed", "roots": [0, 2]}));
    }
}
