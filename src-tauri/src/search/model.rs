//! 索引记录与内存索引。

use super::mirror::AnnotLite;
use super::pinyin;
use super::text::fold;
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

/// 一条记录的检索文本，都已规范化（`fold`），随记录、标注、提示词的改动重算。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Folded {
    pub name: String,
    pub dir: String,
    pub tags: Vec<String>,
    pub note_source: Vec<String>,
    pub hosts: Vec<String>,
    pub prompt: String,
    /// 文件名（去扩展名）、目录名、各标签的拼音变体；不含汉字则为空。
    pub pinyin_name: Vec<String>,
    pub pinyin_dir: Vec<String>,
    pub pinyin_tags: Vec<String>,
}

pub(super) fn host_of(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let auth = rest.split(['/', '?', '#']).next()?;
    let auth = auth.rsplit('@').next()?;
    let host = auth.split(':').next()?;
    (!host.is_empty()).then(|| fold(host))
}

/// 去掉最后一个扩展名（`.hidden` 这类点开头的名字原样返回）。
fn stem_of(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => name,
    }
}

fn build_folded(rel: &str, a: Option<&AnnotLite>, prompt: Option<&String>) -> Folded {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    let dir = match rel.rsplit_once('/') {
        Some((d, _)) => d.rsplit('/').next().unwrap_or(""),
        None => "",
    };
    let mut f = Folded {
        name: fold(name),
        dir: fold(dir),
        prompt: prompt.map(|p| fold(p)).unwrap_or_default(),
        pinyin_name: pinyin::variants(stem_of(name)),
        pinyin_dir: pinyin::variants(dir),
        ..Default::default()
    };
    if let Some(a) = a {
        f.tags = a.tags.iter().map(|t| fold(t)).collect();
        f.pinyin_tags = a.tags.iter().flat_map(|t| pinyin::variants(t)).collect();
        for s in [&a.note, &a.source_title, &a.source_page, &a.source_image]
            .into_iter()
            .flatten()
        {
            f.note_source.push(fold(s));
        }
        for u in [&a.source_page, &a.source_image].into_iter().flatten() {
            if let Some(h) = host_of(u) {
                f.note_source.push(h.clone());
                f.hosts.push(h);
            }
        }
    }
    f
}

pub struct Index {
    pub root: PathBuf,
    pub kind: RootKind,
    pub recs: Vec<Rec>,
    /// 与 `recs` 一一对应的规范化检索文本。
    pub folded: Vec<Folded>,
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
            folded: Vec::new(),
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
        let f = build_folded(
            &rec.rel,
            self.annots.get(&rec.rel),
            self.prompts.get(&rec.rel),
        );
        match self.by_rel.get(&rec.rel) {
            Some(&i) => {
                self.recs[i as usize] = rec;
                self.folded[i as usize] = f;
            }
            None => {
                self.by_rel.insert(rec.rel.clone(), self.recs.len() as u32);
                self.recs.push(rec);
                self.folded.push(f);
            }
        }
    }

    fn refold(&mut self, rel: &str) {
        if let Some(&i) = self.by_rel.get(rel) {
            self.folded[i as usize] =
                build_folded(rel, self.annots.get(rel), self.prompts.get(rel));
        }
    }

    /// 写入标注镜像并更新检索文本。
    pub fn set_annot(&mut self, rel: &str, a: AnnotLite) {
        self.annots.insert(rel.to_string(), a);
        self.refold(rel);
    }

    pub fn clear_annot(&mut self, rel: &str) {
        self.annots.remove(rel);
        self.refold(rel);
    }

    pub fn set_prompt(&mut self, rel: &str, p: Option<String>) {
        match p {
            Some(p) => self.prompts.insert(rel.to_string(), p),
            None => self.prompts.remove(rel),
        };
        self.refold(rel);
    }

    /// 查重算出的内容哈希写回记录：只在记录的大小与修改时间仍是算哈希时的样子才写（期间文件变了，
    /// 记录已被换掉，哈希作废）。写了返回真。
    pub fn set_blake(&mut self, rel: &str, size: u64, mtime_ms: i64, blake: [u8; 16]) -> bool {
        let Some(&i) = self.by_rel.get(rel) else {
            return false;
        };
        let rec = &mut self.recs[i as usize];
        if rec.size != size || rec.mtime_ms != mtime_ms {
            return false;
        }
        if rec.blake != Some(blake) {
            rec.blake = Some(blake);
            self.dirty = true;
        }
        true
    }

    /// 删记录与它的提示词；标注镜像由标注事件管，不动。
    pub fn remove(&mut self, rel: &str) {
        let Some(i) = self.by_rel.remove(rel) else {
            return;
        };
        self.dirty = true;
        self.prompts.remove(rel);
        self.recs.swap_remove(i as usize);
        self.folded.swap_remove(i as usize);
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
        // 目标键上原有的标注与提示词不属于改名后的图，一并丢掉。
        self.prompts.remove(to);
        self.annots.remove(to);
        rec.rel = to.to_string();
        let annot = self.annots.remove(from);
        if let Some(p) = prompt {
            self.prompts.insert(to.to_string(), p);
        }
        if let Some(a) = annot {
            self.annots.insert(to.to_string(), a);
        }
        self.upsert(rec);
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
    fn set_blake_only_when_size_and_mtime_still_match() {
        let mut x = ix();
        x.upsert(Rec::listed("a.png", 5, 7));
        x.dirty = false;
        assert!(!x.set_blake("a.png", 5, 8, [1; 16]));
        assert!(!x.set_blake("nope.png", 5, 7, [1; 16]));
        assert_eq!(x.recs[0].blake, None);
        assert!(!x.dirty);
        assert!(x.set_blake("a.png", 5, 7, [1; 16]));
        assert_eq!(x.recs[0].blake, Some([1; 16]));
        assert!(x.dirty);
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

    #[test]
    fn rename_drops_stale_target_annotation() {
        let mut x = ix();
        x.upsert(Rec::listed("a", 1, 1));
        x.upsert(Rec::listed("b", 1, 1));
        x.set_annot(
            "b",
            AnnotLite {
                rating: Some(4),
                ..Default::default()
            },
        );
        x.set_prompt("b", Some("p".into()));
        x.rename("a", "b");
        assert!(!x.annots.contains_key("b") && !x.prompts.contains_key("b"));
        assert_eq!(x.recs.len(), 1);
        assert_eq!(x.folded.len(), 1);
        assert!(x.folded[0].tags.is_empty() && x.folded[0].prompt.is_empty());
    }

    #[test]
    fn folded_carries_pinyin_for_stem_dir_and_tags() {
        let mut x = ix();
        x.upsert(Rec::listed("角色/设计稿.PNG", 1, 1));
        x.set_annot(
            "角色/设计稿.PNG",
            AnnotLite {
                tags: vec!["赛博".into(), "ronin".into()],
                ..Default::default()
            },
        );
        let f = &x.folded[0];
        assert!(f.pinyin_name.contains(&"sjg".to_string()));
        assert!(!f.pinyin_name.iter().any(|v| v.contains("png")));
        assert!(f.pinyin_dir.contains(&"js".to_string()));
        assert!(f.pinyin_tags.contains(&"sb".to_string()));
        assert!(Rec::listed("abc.png", 1, 1).rel == "abc.png");
        x.upsert(Rec::listed("abc.png", 1, 1));
        assert!(x.folded[1].pinyin_name.is_empty());
    }
}
