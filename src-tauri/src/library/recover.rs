//! 打开素材库时的核对与按内容认回（设计 7.3 的 1 到 4 步）。

use super::follow::{attach_by_content_touched, Disk, Lib};
use super::model::{Fingerprint, LibraryId};
use super::store::purge;
use std::io::Read;
use std::path::Path;

pub struct FileInfo {
    pub rel: String,
    pub size: u64,
    pub mtime_ms: i64,
}

#[derive(Debug, Default, PartialEq)]
pub struct CheckReport {
    /// 被改动的键（调用方据此标脏、通知前端）。
    pub touched: Vec<(LibraryId, String)>,
    /// 活记录里指纹缺失或与磁盘不一致的键，由工作线程在后台补算。
    pub need_fp: Vec<String>,
    /// `list` 返回的图片数；没调用 `list` 时为 0（表示“不知道”）。
    pub count: u64,
}

const CANCEL_EVERY: usize = 64;

/// 流式读文件，取 BLAKE3 的前 16 字节。
pub fn hash_file(path: &Path) -> Option<[u8; 16]> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = blake3::Hasher::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(short(&h))
}

/// 内存字节的指纹，算法与 `hash_file` 相同。
pub fn hash_bytes(b: &[u8]) -> [u8; 16] {
    let mut h = blake3::Hasher::new();
    h.update(b);
    short(&h)
}

fn short(h: &blake3::Hasher) -> [u8; 16] {
    let mut out = [0u8; 16];
    out.copy_from_slice(&h.finalize().as_bytes()[..16]);
    out
}

pub struct RealDisk;

impl Disk for RealDisk {
    fn stat(&self, p: &Path) -> Option<(u64, i64)> {
        crate::catalog::scan::stamp_of(p).map(|s| (s.size, s.mtime_ms))
    }
    fn hash(&self, p: &Path) -> Option<[u8; 16]> {
        hash_file(p)
    }
}

pub fn fingerprint(disk: &dyn Disk, path: &Path) -> Option<Fingerprint> {
    let (size, mtime_ms) = disk.stat(path)?;
    let b3 = disk.hash(path)?;
    Some(Fingerprint { size, mtime_ms, b3 })
}

pub fn check(
    libs: &mut [Lib],
    lib: usize,
    now_ms: i64,
    disk: &dyn Disk,
    list: &mut dyn FnMut() -> Vec<FileInfo>,
    cancel: &dyn Fn() -> bool,
) -> CheckReport {
    let mut report = CheckReport::default();
    if !libs.get(lib).is_some_and(|l| l.writable) {
        return report;
    }
    let before = libs[lib].items.clone();
    let root = libs[lib].root.clone();

    // 第 1 步：活记录对磁盘。
    let live: Vec<String> = libs[lib]
        .items
        .iter()
        .filter(|(_, r)| r.is_live())
        .map(|(k, _)| k.clone())
        .collect();
    let mut cancelled = false;
    for (n, key) in live.iter().enumerate() {
        if n % CANCEL_EVERY == 0 && cancel() {
            cancelled = true;
            break;
        }
        match disk.stat(&root.join(key)) {
            None => {
                if let Some(r) = libs[lib].items.get_mut(key) {
                    r.gone = Some(now_ms);
                    r.t = now_ms;
                }
            }
            Some((size, mtime)) => {
                let fresh = libs[lib]
                    .items
                    .get(key)
                    .and_then(|r| r.fp)
                    .is_some_and(|f| f.size == size && f.mtime_ms == mtime);
                if !fresh {
                    report.need_fp.push(key.clone());
                }
            }
        }
    }

    // 第 2 步：有离开项时列一遍目录，按内容认回。
    let any_gone = libs
        .iter()
        .any(|l| l.writable && l.items.values().any(|r| r.gone.is_some()));
    if !cancelled && any_gone {
        let mut files = list();
        report.count = files.len() as u64;
        files.sort_by(|a, b| a.rel.cmp(&b.rel));
        for (n, f) in files.iter().enumerate() {
            if n % CANCEL_EVERY == 0 && cancel() {
                cancelled = true;
                break;
            }
            if libs[lib].items.get(&f.rel).is_some_and(|r| r.is_live()) {
                continue;
            }
            if let Some(t) = attach_by_content_touched(
                libs,
                lib,
                &f.rel,
                f.size,
                disk,
                &root.join(&f.rel),
                now_ms,
            ) {
                for e in t {
                    if !report.touched.contains(&e) {
                        report.touched.push(e);
                    }
                }
            }
        }
    }

    // 第 4 步：清理过期项。
    if !cancelled {
        purge(&mut libs[lib].items, now_ms);
    }

    let after = &libs[lib].items;
    let mut keys: Vec<&String> = before.keys().chain(after.keys()).collect();
    keys.sort();
    keys.dedup();
    let id = libs[lib].id;
    for k in keys.into_iter().filter(|k| before.get(*k) != after.get(*k)) {
        let e = (id, k.clone());
        if !report.touched.contains(&e) {
            report.touched.push(e);
        }
    }
    report
        .need_fp
        .retain(|k| after.get(k).is_some_and(|r| r.is_live()));
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::model::{LibraryId, Record, RETENTION_MS};
    use std::cell::Cell;
    use std::collections::HashMap;
    use std::path::PathBuf;

    #[derive(Default)]
    struct FakeDisk {
        files: HashMap<PathBuf, (u64, i64, [u8; 16])>,
        hashes: Cell<u32>,
    }
    impl FakeDisk {
        fn with(mut self, p: &str, size: u64, h: u8) -> Self {
            self.files.insert(PathBuf::from(p), (size, 1, [h; 16]));
            self
        }
    }
    impl Disk for FakeDisk {
        fn stat(&self, p: &Path) -> Option<(u64, i64)> {
            self.files.get(p).map(|f| (f.0, f.1))
        }
        fn hash(&self, p: &Path) -> Option<[u8; 16]> {
            self.hashes.set(self.hashes.get() + 1);
            self.files.get(p).map(|f| f.2)
        }
    }

    const NOW: i64 = 1_000_000_000;

    fn rec(tags: &[&str], size: u64, h: u8) -> Record {
        Record {
            t: 5,
            tags: tags.iter().map(|s| s.to_string()).collect(),
            fp: Some(Fingerprint {
                size,
                mtime_ms: 1,
                b3: [h; 16],
            }),
            ..Default::default()
        }
    }
    fn lib(id: u32, root: &str, items: &[(&str, Record)]) -> Lib {
        Lib {
            id: LibraryId(id),
            root: PathBuf::from(root),
            items: items
                .iter()
                .map(|(k, r)| (k.to_string(), r.clone()))
                .collect(),
            writable: true,
        }
    }
    fn fi(rel: &str, size: u64) -> FileInfo {
        FileInfo {
            rel: rel.into(),
            size,
            mtime_ms: 1,
        }
    }
    fn run(libs: &mut [Lib], disk: &FakeDisk, files: Vec<FileInfo>) -> CheckReport {
        let mut files = Some(files);
        check(
            libs,
            0,
            NOW,
            disk,
            &mut || files.take().unwrap_or_default(),
            &|| false,
        )
    }

    #[test]
    fn missing_file_becomes_gone_and_is_found_after_rename() {
        let mut libs = [lib(1, "/X", &[("a.png", rec(&["猫"], 10, 7))])];
        let disk = FakeDisk::default().with("/X/b.png", 10, 7);
        let rep = run(&mut libs, &disk, vec![fi("b.png", 10)]);
        let it = &libs[0].items;
        assert!(it["a.png"].is_clear());
        assert_eq!(it["b.png"].tags, vec!["猫"]);
        assert!(it["b.png"].gone.is_none());
        assert_eq!(rep.count, 1);
        assert!(rep.touched.contains(&(LibraryId(1), "a.png".to_string())));
        assert!(rep.touched.contains(&(LibraryId(1), "b.png".to_string())));
    }

    #[test]
    fn same_size_different_content_is_not_attached() {
        let mut libs = [lib(1, "/X", &[("a.png", rec(&["猫"], 10, 7))])];
        let disk = FakeDisk::default().with("/X/b.png", 10, 8);
        run(&mut libs, &disk, vec![fi("b.png", 10)]);
        assert_eq!(libs[0].items["a.png"].gone, Some(NOW));
        assert!(!libs[0].items.contains_key("b.png"));
    }

    #[test]
    fn recover_attaches_only_first_of_identical() {
        let mut libs = [lib(1, "/X", &[("a.png", rec(&["猫"], 10, 7))])];
        let disk = FakeDisk::default()
            .with("/X/y.png", 10, 7)
            .with("/X/x.png", 10, 7);
        run(&mut libs, &disk, vec![fi("y.png", 10), fi("x.png", 10)]);
        assert_eq!(libs[0].items["x.png"].tags, vec!["猫"]);
        assert!(!libs[0].items.contains_key("y.png"));
    }

    #[test]
    fn changed_content_keeps_record_and_requests_fp() {
        let mut libs = [lib(1, "/X", &[("a.png", rec(&["猫"], 10, 7))])];
        let disk = FakeDisk::default().with("/X/a.png", 20, 7);
        let rep = run(&mut libs, &disk, vec![fi("a.png", 20)]);
        assert!(libs[0].items["a.png"].is_live());
        assert_eq!(rep.need_fp, vec!["a.png".to_string()]);
    }

    #[test]
    fn list_not_called_without_gone_items() {
        let mut libs = [lib(1, "/X", &[("a.png", rec(&["猫"], 10, 7))])];
        let mut disk = FakeDisk::default().with("/X/a.png", 10, 7);
        disk.files
            .insert(PathBuf::from("/X/a.png"), (10, 1, [7; 16]));
        let called = Cell::new(false);
        let rep = check(
            &mut libs,
            0,
            NOW,
            &disk,
            &mut || {
                called.set(true);
                vec![]
            },
            &|| false,
        );
        assert!(!called.get());
        assert_eq!(rep.count, 0);
        assert!(rep.need_fp.is_empty());
    }

    #[test]
    fn gone_items_from_other_library_can_attach_here() {
        let mut g = rec(&["猫"], 10, 7);
        g.gone = Some(10);
        let mut libs = [lib(1, "/X", &[]), lib(2, "/Y", &[("old.png", g)])];
        let disk = FakeDisk::default().with("/X/n.png", 10, 7);
        let rep = run(&mut libs, &disk, vec![fi("n.png", 10)]);
        assert_eq!(libs[0].items["n.png"].tags, vec!["猫"]);
        assert!(libs[1].items["old.png"].is_clear());
        assert!(rep.touched.contains(&(LibraryId(2), "old.png".to_string())));
        assert!(rep.touched.contains(&(LibraryId(1), "n.png".to_string())));
    }

    #[test]
    fn hash_only_called_for_size_matches() {
        let mut libs = [lib(1, "/X", &[("a.png", rec(&["猫"], 10, 7))])];
        let mut disk = FakeDisk::default();
        let mut files = vec![];
        for i in 0..10u64 {
            let name = format!("f{i}.png");
            disk = disk.with(&format!("/X/{name}"), if i == 4 { 10 } else { 100 + i }, 7);
            files.push(fi(&name, if i == 4 { 10 } else { 100 + i }));
        }
        run(&mut libs, &disk, files);
        assert_eq!(disk.hashes.get(), 1);
        assert_eq!(libs[0].items["f4.png"].tags, vec!["猫"]);
    }

    #[test]
    fn expired_items_are_purged() {
        let mut old = rec(&["猫"], 10, 7);
        old.gone = Some(NOW - RETENTION_MS - 1);
        let cleared = Record {
            t: NOW - RETENTION_MS - 1,
            ..Default::default()
        };
        let mut libs = [lib(1, "/X", &[("a.png", old), ("b.png", cleared)])];
        let rep = run(&mut libs, &FakeDisk::default(), vec![]);
        assert!(libs[0].items.is_empty());
        assert!(rep.touched.contains(&(LibraryId(1), "a.png".to_string())));
        assert!(rep.touched.contains(&(LibraryId(1), "b.png".to_string())));
    }

    #[test]
    fn cancel_stops_work_and_read_only_is_untouched() {
        let mut libs = [lib(1, "/X", &[("a.png", rec(&["猫"], 10, 7))])];
        let rep = check(
            &mut libs,
            0,
            NOW,
            &FakeDisk::default(),
            &mut || vec![],
            &|| true,
        );
        assert!(libs[0].items["a.png"].is_live());
        assert!(rep.touched.is_empty());
        libs[0].writable = false;
        let rep = run(&mut libs, &FakeDisk::default(), vec![]);
        assert!(libs[0].items["a.png"].is_live());
        assert_eq!(rep, CheckReport::default());
    }

    #[test]
    fn fingerprint_stats_and_hashes() {
        let disk = FakeDisk::default().with("/X/a.png", 10, 7);
        let fp = fingerprint(&disk, Path::new("/X/a.png")).unwrap();
        assert_eq!((fp.size, fp.mtime_ms, fp.b3), (10, 1, [7; 16]));
        assert!(fingerprint(&disk, Path::new("/X/none.png")).is_none());
    }

    #[test]
    fn real_hash_streams_file() {
        let dir = std::env::temp_dir().join(format!("glance-rec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("a.bin");
        let data = vec![3u8; 200_000];
        std::fs::write(&p, &data).unwrap();
        let full = blake3::hash(&data);
        let want = &full.as_bytes()[..16];
        assert_eq!(&hash_file(&p).unwrap()[..], want);
        let fp = fingerprint(&RealDisk, &p).unwrap();
        assert_eq!(fp.size, 200_000);
        std::fs::remove_dir_all(&dir).ok();
    }
}
