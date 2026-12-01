//! 已收过的图：在目标素材库里按内容找相同的图片。

use std::collections::HashMap;
use std::path::PathBuf;

use crate::library::recover::hash_file;
use crate::library::state::GLANCE_DIR;

/// 第一次 `find` 时遍历库建“大小 → 路径”表，之后只靠 `add` 追加。
pub struct ContentIndex {
    root: PathBuf,
    by_size: Option<HashMap<u64, Vec<PathBuf>>>,
}

impl ContentIndex {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            by_size: None,
        }
    }

    fn build(&self) -> HashMap<u64, Vec<PathBuf>> {
        let mut map: HashMap<u64, Vec<PathBuf>> = HashMap::new();
        let walker = walkdir::WalkDir::new(&self.root)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| {
                if e.depth() == 0 || !e.file_type().is_dir() {
                    return true;
                }
                let name = e.file_name().to_string_lossy();
                name != GLANCE_DIR && !name.starts_with('.')
            });
        for e in walker.flatten() {
            if !e.file_type().is_file() || !crate::catalog::scan::is_image_path(e.path()) {
                continue;
            }
            if let Ok(m) = e.metadata() {
                map.entry(m.len()).or_default().push(e.into_path());
            }
        }
        map
    }

    pub fn find(&mut self, size: u64, b3: &[u8; 16]) -> Option<PathBuf> {
        if self.by_size.is_none() {
            self.by_size = Some(self.build());
        }
        let list = self.by_size.as_ref()?.get(&size)?;
        list.iter()
            .find(|p| hash_file(p).as_ref() == Some(b3))
            .cloned()
    }

    pub fn add(&mut self, path: PathBuf, size: u64) {
        if let Some(m) = self.by_size.as_mut() {
            m.entry(size).or_default().push(path);
        }
        // 表还没建：之后建表时会扫到磁盘上的这个文件。
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::recover::hash_bytes;
    use std::fs;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("glance-dedup-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn hash_bytes_matches_hash_file() {
        let d = tmp("hash");
        let data: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let p = d.join("a.png");
        fs::write(&p, &data).unwrap();
        assert_eq!(hash_bytes(&data), hash_file(&p).unwrap());
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn finds_identical_in_subfolder() {
        let d = tmp("sub");
        fs::create_dir_all(d.join("a")).unwrap();
        fs::write(d.join("a/x.png"), b"hello-image").unwrap();
        let mut ix = ContentIndex::new(d.clone());
        let got = ix.find(11, &hash_bytes(b"hello-image"));
        assert_eq!(got, Some(d.join("a/x.png")));
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn same_size_different_content_none() {
        let d = tmp("diff");
        fs::write(d.join("x.png"), b"aaaaaaaa").unwrap();
        let mut ix = ContentIndex::new(d.clone());
        assert_eq!(ix.find(8, &hash_bytes(b"bbbbbbbb")), None);
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn ignores_glance_and_hidden_dirs() {
        let d = tmp("hid");
        for sub in [".glance", ".cache"] {
            fs::create_dir_all(d.join(sub)).unwrap();
            fs::write(d.join(sub).join("x.png"), b"same-bytes").unwrap();
        }
        fs::write(d.join("note.txt"), b"same-bytes").unwrap();
        let mut ix = ContentIndex::new(d.clone());
        assert_eq!(ix.find(10, &hash_bytes(b"same-bytes")), None);
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn added_file_found_without_rescan() {
        let d = tmp("add");
        fs::write(d.join("seed.png"), b"seed").unwrap();
        let mut ix = ContentIndex::new(d.clone());
        assert_eq!(ix.find(4, &hash_bytes(b"zzzz")), None); // 建表
        fs::write(d.join("new.png"), b"newbytes").unwrap();
        fs::write(d.join("sneaky.png"), b"sneaky!!").unwrap();
        ix.add(d.join("new.png"), 8);
        assert_eq!(
            ix.find(8, &hash_bytes(b"newbytes")),
            Some(d.join("new.png"))
        );
        // 磁盘上有但没 add：说明没有重扫
        assert_eq!(ix.find(8, &hash_bytes(b"sneaky!!")), None);
        fs::remove_dir_all(&d).ok();
    }
}
