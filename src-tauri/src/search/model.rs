//! 索引记录与内存索引。

use super::mirror::AnnotLite;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

/// 记录处理到哪一步：只有路径 / 元数据齐全 / 特征齐全 / 读不出。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Listed,
    Meta,
    Featured,
    Unreadable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fmt {
    Jpeg,
    Png,
    Webp,
    Gif,
    Bmp,
    Heic,
    Heif,
    Avif,
    Svg,
    Tga,
    Tiff,
    Psd,
}

pub const F_ALPHA: u8 = 1;
pub const F_ANIMATED: u8 = 1 << 1;
pub const F_GPS: u8 = 1 << 2;
pub const F_AI: u8 = 1 << 3;
pub const F_MULTIPAGE: u8 = 1 << 4;
pub const F_VECTOR: u8 = 1 << 5;

#[derive(Clone, Debug, PartialEq)]
pub struct Rec {
    pub rel: String,
    pub size: u64,
    pub mtime_ms: i64,
    pub w: u32,
    pub h: u32,
    /// 墙上时间毫秒（把当地时间当 UTC 编码）。
    pub shot_ms: Option<i64>,
    pub fmt: Option<Fmt>,
    pub flags: u8,
    /// 相机字典序号加一；0 = 无。
    pub camera: u16,
    pub colors: Vec<([u8; 3], u8)>,
    pub alpha_share: u8,
    pub hash: Option<(u64, u64)>,
    pub blake: Option<[u8; 16]>,
    pub stage: Stage,
}

impl Rec {
    /// 刚列出、元数据未读的记录。
    pub fn listed(rel: &str, size: u64, mtime_ms: i64) -> Rec {
        Rec {
            rel: rel.to_string(),
            size,
            mtime_ms,
            w: 0,
            h: 0,
            shot_ms: None,
            fmt: None,
            flags: 0,
            camera: 0,
            colors: Vec::new(),
            alpha_share: 0,
            hash: None,
            blake: None,
            stage: Stage::Listed,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RootKind {
    Lib { uid: String },
    Dir,
}

pub struct Index {
    pub root: PathBuf,
    pub kind: RootKind,
    pub recs: Vec<Rec>,
    pub by_rel: HashMap<String, u32>,
    pub cameras: Vec<String>,
    pub annots: HashMap<String, AnnotLite>,
    pub prompts: HashMap<String, String>,
    pub dirty: bool,
}

impl Index {
    pub fn new(root: PathBuf, kind: RootKind) -> Index {
        Index {
            root,
            kind,
            recs: Vec::new(),
            by_rel: HashMap::new(),
            cameras: Vec::new(),
            annots: HashMap::new(),
            prompts: HashMap::new(),
            dirty: false,
        }
    }

    /// 同键覆盖，否则追加。
    pub fn upsert(&mut self, rec: Rec) {
        self.dirty = true;
        match self.by_rel.get(&rec.rel) {
            Some(&i) => self.recs[i as usize] = rec,
            None => {
                self.by_rel.insert(rec.rel.clone(), self.recs.len() as u32);
                self.recs.push(rec);
            }
        }
    }

    /// 删记录与它的提示词；标注镜像由标注事件管，不动。
    pub fn remove(&mut self, rel: &str) {
        let Some(i) = self.by_rel.remove(rel) else {
            return;
        };
        self.dirty = true;
        self.prompts.remove(rel);
        self.recs.swap_remove(i as usize);
        if let Some(moved) = self.recs.get(i as usize) {
            self.by_rel.insert(moved.rel.clone(), i);
        }
    }

    /// 改名：特征、标注镜像、提示词跟着键走；目标键上原有的记录被顶掉。
    pub fn rename(&mut self, from: &str, to: &str) {
        if from == to {
            return;
        }
        let Some(&i) = self.by_rel.get(from) else {
            return;
        };
        let mut rec = self.recs[i as usize].clone();
        let prompt = self.prompts.remove(from);
        self.remove(from);
        self.remove(to);
        self.prompts.remove(to);
        rec.rel = to.to_string();
        let annot = self.annots.remove(from);
        self.upsert(rec);
        if let Some(p) = prompt {
            self.prompts.insert(to.to_string(), p);
        }
        if let Some(a) = annot {
            self.annots.insert(to.to_string(), a);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ix() -> Index {
        Index::new(PathBuf::from("/r"), RootKind::Dir)
    }

    #[test]
    fn upsert_replaces_same_key() {
        let mut x = ix();
        x.upsert(Rec::listed("a.png", 1, 1));
        x.upsert(Rec::listed("a.png", 2, 2));
        assert_eq!(x.recs.len(), 1);
        assert_eq!(x.recs[0].size, 2);
    }

    #[test]
    fn remove_keeps_map_consistent() {
        let mut x = ix();
        for n in ["a", "b", "c"] {
            x.upsert(Rec::listed(n, 1, 1));
        }
        x.remove("a");
        assert_eq!(x.recs.len(), 2);
        for (i, r) in x.recs.iter().enumerate() {
            assert_eq!(x.by_rel[&r.rel], i as u32);
        }
        assert!(!x.by_rel.contains_key("a"));
    }

    #[test]
    fn rename_carries_features_annots_and_prompt() {
        let mut x = ix();
        let mut r = Rec::listed("a.png", 5, 7);
        r.w = 10;
        r.stage = Stage::Featured;
        x.upsert(r);
        x.upsert(Rec::listed("z.png", 1, 1));
        x.annots.insert(
            "a.png".into(),
            AnnotLite {
                rating: Some(3),
                ..Default::default()
            },
        );
        x.prompts.insert("a.png".into(), "cat".into());
        x.rename("a.png", "b/c.png");
        assert!(!x.by_rel.contains_key("a.png"));
        let i = x.by_rel["b/c.png"] as usize;
        assert_eq!(x.recs[i].w, 10);
        assert_eq!(x.recs[i].stage, Stage::Featured);
        assert_eq!(x.annots["b/c.png"].rating, Some(3));
        assert_eq!(x.prompts["b/c.png"], "cat");
        assert!(!x.annots.contains_key("a.png") && !x.prompts.contains_key("a.png"));
        assert_eq!(x.recs.len(), 2);
        for (i, r) in x.recs.iter().enumerate() {
            assert_eq!(x.by_rel[&r.rel], i as u32);
        }
    }
}
