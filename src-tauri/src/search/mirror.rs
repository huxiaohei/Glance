//! 标注镜像：素材库工作线程发给索引线程的标注快照（只含搜索用得到的字段）。

use std::path::PathBuf;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AnnotLite {
    pub tags: Vec<String>,
    pub rating: Option<u8>,
    pub note: Option<String>,
    pub source_title: Option<String>,
    pub source_page: Option<String>,
    pub source_image: Option<String>,
    pub collected_ms: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mirror {
    /// 全量：库载入、合并、恢复、核对完成后。
    Lib {
        uid: String,
        root: PathBuf,
        items: Vec<(String, AnnotLite)>,
    },
    /// 增量：每次标注改动。
    Delta {
        uid: String,
        upserts: Vec<(String, AnnotLite)>,
        removes: Vec<String>,
    },
    /// 库移除或离线。
    LibGone { uid: String },
}
