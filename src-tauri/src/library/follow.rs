//! 文件变化后标注的跟随规则（纯函数，磁盘通过 `Disk` 注入）。

use super::model::{Items, LibraryId, Record};
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Moved { from: PathBuf, to: PathBuf },
    Copied { from: PathBuf, to: PathBuf },
    Derived { from: PathBuf, to: PathBuf },
    Replaced { path: PathBuf },
    Removed { path: PathBuf },
    Appeared { path: PathBuf, restored: bool },
}

pub struct Lib {
    pub id: LibraryId,
    pub root: PathBuf,
    pub items: Items,
    pub writable: bool,
}

pub trait Disk {
    /// `(size, mtime_ms)`，不存在为 `None`。
    fn stat(&self, p: &Path) -> Option<(u64, i64)>;
    fn hash(&self, p: &Path) -> Option<[u8; 16]>;
}

type Touched = Vec<(LibraryId, String)>;

fn comp_eq(a: Component, b: Component) -> bool {
    if cfg!(windows) {
        a.as_os_str().to_string_lossy().to_lowercase()
            == b.as_os_str().to_string_lossy().to_lowercase()
    } else {
        a == b
    }
}

/// 按组件判断前缀并取相对键（任务 5 再换成 `paths::contains`）。
fn strip_root(root: &Path, path: &Path) -> Option<String> {
    let mut pc = path.components();
    for r in root.components() {
        if !comp_eq(r, pc.next()?) {
            return None;
        }
    }
    let mut parts = Vec::new();
    for c in pc {
        match c {
            Component::Normal(s) => parts.push(s.to_string_lossy().into_owned()),
            _ => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

pub fn locate(libs: &[Lib], path: &Path) -> Option<(usize, String)> {
    libs.iter()
        .enumerate()
        .find_map(|(i, l)| strip_root(&l.root, path).map(|k| (i, k)))
}

fn touch(out: &mut Touched, libs: &[Lib], lib: usize, key: &str) {
    let e = (libs[lib].id, key.to_string());
    if !out.contains(&e) {
        out.push(e);
    }
}

fn is_live(libs: &[Lib], lib: usize, key: &str) -> bool {
    libs[lib].items.get(key).is_some_and(Record::is_live)
}

/// 路径落在可写库里时的 (库下标, 键)。
fn locate_writable(libs: &[Lib], path: &Path) -> Option<(usize, String)> {
    locate(libs, path).filter(|(i, _)| libs[*i].writable)
}

/// 目标键上若是带内容与指纹的离开项，先原样改存到别名键
/// `<键>~gone-<gone_ms>`（被占用则加 `-2`、`-3`…），免得写入把它覆盖掉。
fn preserve_gone(libs: &mut [Lib], lib: usize, key: &str, out: &mut Touched) {
    let Some(r) = libs[lib].items.get(key) else {
        return;
    };
    let Some(g) = r.gone else { return };
    if !r.has_content() || r.fp.is_none() {
        return;
    }
    let base = format!("{key}~gone-{g}");
    let mut alt = base.clone();
    let mut n = 2;
    while libs[lib].items.contains_key(&alt) {
        alt = format!("{base}-{n}");
        n += 1;
    }
    if let Some(rec) = libs[lib].items.remove(key) {
        libs[lib].items.insert(alt.clone(), rec);
        touch(out, libs, lib, &alt);
    }
}

fn attach_inner(
    libs: &mut [Lib],
    lib: usize,
    key: &str,
    size: u64,
    disk: &dyn Disk,
    path: &Path,
    now: i64,
) -> Option<Touched> {
    if !libs.get(lib)?.writable || is_live(libs, lib, key) {
        return None;
    }
    // 先按大小找候选（库按切片顺序、键按字典序）；哈希只算一次。
    let candidates: Vec<(usize, String)> = libs
        .iter()
        .enumerate()
        .filter(|(_, l)| l.writable)
        .flat_map(|(i, l)| {
            l.items
                .iter()
                .filter(|(_, r)| {
                    r.gone.is_some() && r.has_content() && r.fp.is_some_and(|f| f.size == size)
                })
                .map(move |(k, _)| (i, k.clone()))
        })
        .collect();
    if candidates.is_empty() {
        return None;
    }
    let h = disk.hash(path)?;
    let (si, sk) = candidates
        .into_iter()
        .find(|(i, k)| libs[*i].items[k].fp.is_some_and(|f| f.b3 == h))?;
    let mut rec = libs[si].items.get(&sk)?.clone();
    libs[si].items.insert(
        sk.clone(),
        Record {
            t: now,
            ..Default::default()
        },
    );
    rec.gone = None;
    rec.t = now;
    if let (Some(fp), Some((_, mtime))) = (rec.fp.as_mut(), disk.stat(path)) {
        fp.mtime_ms = mtime;
    }
    let mut out = Touched::new();
    preserve_gone(libs, lib, key, &mut out);
    libs[lib].items.insert(key.to_string(), rec);
    touch(&mut out, libs, si, &sk);
    touch(&mut out, libs, lib, key);
    Some(out)
}

pub fn attach_by_content(
    libs: &mut [Lib],
    lib: usize,
    key: &str,
    size: u64,
    disk: &dyn Disk,
    path: &Path,
    now_ms: i64,
) -> bool {
    attach_inner(libs, lib, key, size, disk, path, now_ms).is_some()
}

/// 同 `attach_by_content`，成功时返回被改动的 (库号, 键)（含别的库里被认走的离开项）。
pub(crate) fn attach_by_content_touched(
    libs: &mut [Lib],
    lib: usize,
    key: &str,
    size: u64,
    disk: &dyn Disk,
    path: &Path,
    now_ms: i64,
) -> Option<Vec<(LibraryId, String)>> {
    attach_inner(libs, lib, key, size, disk, path, now_ms)
}

fn attach_here(
    libs: &mut [Lib],
    lib: usize,
    key: &str,
    disk: &dyn Disk,
    path: &Path,
    now: i64,
    out: &mut Touched,
) {
    if let Some((size, _)) = disk.stat(path)
        && let Some(t) = attach_inner(libs, lib, key, size, disk, path, now)
    {
        for (id, k) in t {
            if !out.contains(&(id, k.clone())) {
                out.push((id, k));
            }
        }
    }
}

pub fn apply(
    libs: &mut [Lib],
    changes: &[Change],
    now_ms: i64,
    disk: &dyn Disk,
) -> Vec<(LibraryId, String)> {
    let mut out = Touched::new();
    for ch in changes {
        match ch {
            Change::Moved { from, to } => {
                let src = locate_writable(libs, from);
                let dst = locate_writable(libs, to);
                match src {
                    Some((fi, fk)) => {
                        if !is_live(libs, fi, &fk) {
                            continue;
                        }
                        if let Some((ti, tk)) = &dst {
                            if is_live(libs, *ti, tk) {
                                continue;
                            }
                            let mut rec = libs[fi].items[&fk].clone();
                            rec.t = now_ms;
                            preserve_gone(libs, *ti, tk, &mut out);
                            libs[*ti].items.insert(tk.clone(), rec);
                            if (fi, &fk) != (*ti, tk) {
                                libs[fi].items.insert(
                                    fk.clone(),
                                    Record {
                                        t: now_ms,
                                        ..Default::default()
                                    },
                                );
                            }
                            touch(&mut out, libs, fi, &fk);
                            touch(&mut out, libs, *ti, tk);
                        } else if let Some(r) = libs[fi].items.get_mut(&fk) {
                            r.gone = Some(now_ms);
                            r.t = now_ms;
                            touch(&mut out, libs, fi, &fk);
                        }
                    }
                    None => {
                        // 来自库外（或只读库）：到可写库里按内容认回。
                        if locate_writable(libs, from).is_none()
                            && let Some((ti, tk)) = dst
                        {
                            attach_here(libs, ti, &tk, disk, to, now_ms, &mut out);
                        }
                    }
                }
            }
            Change::Copied { from, to } | Change::Derived { from, to } => {
                let derived = matches!(ch, Change::Derived { .. });
                let Some((fi, fk)) = locate(libs, from) else {
                    continue;
                };
                let Some((ti, tk)) = locate_writable(libs, to) else {
                    continue;
                };
                if !is_live(libs, fi, &fk) || is_live(libs, ti, &tk) {
                    continue;
                }
                let src = &libs[fi].items[&fk];
                let rec = if derived {
                    Record {
                        t: now_ms,
                        tags: src.tags.clone(),
                        source: src.source.clone(),
                        ..Default::default()
                    }
                } else {
                    Record {
                        t: now_ms,
                        fp: None,
                        gone: None,
                        ..src.clone()
                    }
                };
                if !rec.has_content() {
                    continue;
                }
                preserve_gone(libs, ti, &tk, &mut out);
                libs[ti].items.insert(tk.clone(), rec);
                touch(&mut out, libs, ti, &tk);
            }
            Change::Replaced { path } => {
                let Some((i, k)) = locate_writable(libs, path) else {
                    continue;
                };
                if let Some(r) = libs[i].items.get_mut(&k)
                    && r.is_live()
                    && r.fp.is_some()
                {
                    r.fp = None;
                    r.t = now_ms;
                    touch(&mut out, libs, i, &k);
                }
            }
            Change::Removed { path } => {
                let Some((i, k)) = locate_writable(libs, path) else {
                    continue;
                };
                if let Some(r) = libs[i].items.get_mut(&k)
                    && r.is_live()
                {
                    r.gone = Some(now_ms);
                    r.t = now_ms;
                    touch(&mut out, libs, i, &k);
                }
            }
            Change::Appeared { path, restored } => {
                let Some((i, k)) = locate_writable(libs, path) else {
                    continue;
                };
                if is_live(libs, i, &k) {
                    continue;
                }
                let same_key = libs[i]
                    .items
                    .get(&k)
                    .filter(|r| r.gone.is_some() && r.has_content())
                    .map(|r| r.fp.map(|f| f.size));
                let size_ok = match same_key {
                    None => false,
                    Some(_) if *restored => true,
                    Some(fp_size) => fp_size.is_some() && fp_size == disk.stat(path).map(|s| s.0),
                };
                if size_ok {
                    if let Some(r) = libs[i].items.get_mut(&k) {
                        r.gone = None;
                        r.t = now_ms;
                    }
                    touch(&mut out, libs, i, &k);
                } else {
                    attach_here(libs, i, &k, disk, path, now_ms, &mut out);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::model::{Fingerprint, Source};
    use std::collections::HashMap;

    #[derive(Default)]
    struct FakeDisk {
        files: HashMap<PathBuf, (u64, i64, [u8; 16])>,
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
            self.files.get(p).map(|f| f.2)
        }
    }

    const NOW: i64 = 1_000_000;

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
    fn tagged(t: i64, tags: &[&str]) -> Record {
        Record {
            t,
            tags: tags.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }
    fn full() -> Record {
        Record {
            t: 5,
            tags: vec!["a".into()],
            rating: Some(4),
            note: Some("n".into()),
            source: Some(Source {
                page: "p".into(),
                title: "t".into(),
                image: "i".into(),
                collected_ms: 1,
            }),
            fp: Some(Fingerprint {
                size: 10,
                mtime_ms: 1,
                b3: [7; 16],
            }),
            gone: None,
        }
    }
    fn mv(a: &str, b: &str) -> Change {
        Change::Moved {
            from: a.into(),
            to: b.into(),
        }
    }

    #[test]
    fn locate_is_component_wise() {
        let libs = [lib(1, "/lib/X", &[])];
        assert_eq!(
            locate(&libs, Path::new("/lib/X/sub/a b#.png")),
            Some((0, "sub/a b#.png".into()))
        );
        assert_eq!(locate(&libs, Path::new("/lib/Xy/a.png")), None);
        assert_eq!(locate(&libs, Path::new("/lib/X")), None);
        assert_eq!(locate(&libs, Path::new("/lib/X/../a.png")), None);
    }

    #[test]
    fn move_within_library_rekeys_and_leaves_clear_record() {
        let mut libs = [lib(1, "/X", &[("a.png", tagged(1, &["猫"]))])];
        let touched = apply(
            &mut libs,
            &[mv("/X/a.png", "/X/sub/b.png")],
            NOW,
            &FakeDisk::default(),
        );
        let it = &libs[0].items;
        assert_eq!(it["sub/b.png"].tags, vec!["猫"]);
        assert_eq!(it["sub/b.png"].t, NOW);
        assert!(it["a.png"].is_clear());
        assert_eq!(it["a.png"].t, NOW);
        assert_eq!(touched.len(), 2);
    }

    #[test]
    fn move_to_other_library() {
        let mut libs = [
            lib(1, "/X", &[("a.png", tagged(1, &["猫"]))]),
            lib(2, "/Y", &[]),
        ];
        let touched = apply(
            &mut libs,
            &[mv("/X/a.png", "/Y/a.png")],
            NOW,
            &FakeDisk::default(),
        );
        assert!(libs[0].items["a.png"].is_clear());
        assert_eq!(libs[1].items["a.png"].tags, vec!["猫"]);
        assert!(touched.contains(&(LibraryId(1), "a.png".into())));
        assert!(touched.contains(&(LibraryId(2), "a.png".into())));
    }

    #[test]
    fn move_out_of_libraries_becomes_gone_with_fp() {
        let mut libs = [lib(1, "/X", &[("a.png", full())])];
        apply(
            &mut libs,
            &[mv("/X/a.png", "/elsewhere/a.png")],
            NOW,
            &FakeDisk::default(),
        );
        let r = &libs[0].items["a.png"];
        assert_eq!(r.gone, Some(NOW));
        assert_eq!(r.t, NOW);
        assert_eq!(r.fp, full().fp);
        assert_eq!(r.tags, vec!["a"]);
    }

    #[test]
    fn move_in_from_outside_reattaches_by_content() {
        let mut gone = full();
        gone.gone = Some(10);
        let mut libs = [lib(1, "/X", &[("old.png", gone)]), lib(2, "/Y", &[])];
        let disk = FakeDisk::default().with("/Y/new.png", 10, 7);
        apply(&mut libs, &[mv("/outside/x.png", "/Y/new.png")], NOW, &disk);
        assert_eq!(libs[1].items["new.png"].tags, vec!["a"]);
        assert!(libs[1].items["new.png"].gone.is_none());
        assert!(libs[0].items["old.png"].is_clear());
    }

    #[test]
    fn copy_duplicates_everything() {
        let mut libs = [lib(1, "/X", &[("a.png", full())])];
        apply(
            &mut libs,
            &[Change::Copied {
                from: "/X/a.png".into(),
                to: "/X/c.png".into(),
            }],
            NOW,
            &FakeDisk::default(),
        );
        let c = &libs[0].items["c.png"];
        assert_eq!(c.tags, vec!["a"]);
        assert_eq!(c.rating, Some(4));
        assert_eq!(c.note.as_deref(), Some("n"));
        assert!(c.source.is_some());
        assert_eq!(c.fp, None);
        assert_eq!(c.t, NOW);
        assert_eq!(libs[0].items["a.png"], full());
    }

    #[test]
    fn derive_inherits_tags_and_source_only() {
        let mut libs = [lib(1, "/X", &[("a.png", full())]), lib(2, "/Y", &[])];
        apply(
            &mut libs,
            &[Change::Derived {
                from: "/X/a.png".into(),
                to: "/Y/a_c.png".into(),
            }],
            NOW,
            &FakeDisk::default(),
        );
        let d = &libs[1].items["a_c.png"];
        assert_eq!(d.tags, vec!["a"]);
        assert!(d.source.is_some());
        assert_eq!(d.rating, None);
        assert_eq!(d.note, None);
        assert_eq!(d.fp, None);
    }

    #[test]
    fn replaced_keeps_record_and_drops_fp() {
        let mut libs = [lib(1, "/X", &[("a.png", full())])];
        let touched = apply(
            &mut libs,
            &[Change::Replaced {
                path: "/X/a.png".into(),
            }],
            NOW,
            &FakeDisk::default(),
        );
        let r = &libs[0].items["a.png"];
        assert_eq!(r.fp, None);
        assert_eq!(r.tags, vec!["a"]);
        assert_eq!(r.t, NOW);
        assert_eq!(touched, vec![(LibraryId(1), "a.png".to_string())]);
    }

    #[test]
    fn removed_becomes_gone() {
        let mut libs = [lib(1, "/X", &[("a.png", full())])];
        apply(
            &mut libs,
            &[Change::Removed {
                path: "/X/a.png".into(),
            }],
            NOW,
            &FakeDisk::default(),
        );
        let r = &libs[0].items["a.png"];
        assert_eq!(r.gone, Some(NOW));
        assert_eq!(r.t, NOW);
        assert!(r.fp.is_some());
    }

    #[test]
    fn appeared_restored_reattaches_same_key_without_size_check() {
        let mut gone = full();
        gone.gone = Some(10);
        let mut libs = [lib(1, "/X", &[("a.png", gone)])];
        let disk = FakeDisk::default().with("/X/a.png", 999, 1);
        apply(
            &mut libs,
            &[Change::Appeared {
                path: "/X/a.png".into(),
                restored: true,
            }],
            NOW,
            &disk,
        );
        let r = &libs[0].items["a.png"];
        assert!(r.gone.is_none());
        assert_eq!(r.tags, vec!["a"]);
        assert_eq!(r.t, NOW);
    }

    #[test]
    fn appeared_unrestored_same_key_needs_same_size() {
        let mut gone = full();
        gone.gone = Some(10);
        let ap = Change::Appeared {
            path: "/X/a.png".into(),
            restored: false,
        };
        // 大小对得上：挂回
        let mut libs = [lib(1, "/X", &[("a.png", gone.clone())])];
        apply(
            &mut libs,
            &[ap.clone()],
            NOW,
            &FakeDisk::default().with("/X/a.png", 10, 1),
        );
        assert!(libs[0].items["a.png"].is_live());
        // 大小对不上、内容也对不上：保持离开项
        let mut libs = [lib(1, "/X", &[("a.png", gone)])];
        let touched = apply(
            &mut libs,
            &[ap],
            NOW,
            &FakeDisk::default().with("/X/a.png", 11, 1),
        );
        assert_eq!(libs[0].items["a.png"].gone, Some(10));
        assert!(touched.is_empty());
    }

    #[test]
    fn applying_twice_is_idempotent() {
        let mut libs = [lib(1, "/X", &[("a.png", full())])];
        let changes = [
            mv("/X/a.png", "/X/b.png"),
            Change::Copied {
                from: "/X/b.png".into(),
                to: "/X/c.png".into(),
            },
            Change::Removed {
                path: "/X/b.png".into(),
            },
        ];
        let d = FakeDisk::default();
        let first = apply(&mut libs, &changes, NOW, &d);
        assert!(!first.is_empty());
        let snapshot = libs[0].items.clone();
        let second = apply(&mut libs, &changes, NOW + 5, &d);
        assert!(second.is_empty());
        assert_eq!(libs[0].items, snapshot);
    }

    #[test]
    fn read_only_library_is_untouched() {
        let mut libs = [lib(1, "/X", &[("a.png", full())]), lib(2, "/Y", &[])];
        libs[0].writable = false;
        let before = libs[0].items.clone();
        let touched = apply(
            &mut libs,
            &[mv("/X/a.png", "/Y/a.png")],
            NOW,
            &FakeDisk::default(),
        );
        assert_eq!(libs[0].items, before);
        assert!(touched.iter().all(|(id, _)| *id != LibraryId(1)));
        apply(
            &mut libs,
            &[Change::Removed {
                path: "/X/a.png".into(),
            }],
            NOW,
            &FakeDisk::default(),
        );
        assert_eq!(libs[0].items, before);
    }

    #[test]
    fn paths_outside_any_library_are_ignored() {
        let mut libs = [lib(1, "/X", &[("a.png", full())])];
        let before = libs[0].items.clone();
        let changes = [
            mv("/o/a.png", "/o/b.png"),
            Change::Copied {
                from: "/o/a.png".into(),
                to: "/o/c.png".into(),
            },
            Change::Removed {
                path: "/o/a.png".into(),
            },
            Change::Replaced {
                path: "/o/a.png".into(),
            },
            Change::Appeared {
                path: "/o/a.png".into(),
                restored: false,
            },
        ];
        let touched = apply(&mut libs, &changes, NOW, &FakeDisk::default());
        assert!(touched.is_empty());
        assert_eq!(libs[0].items, before);
    }

    #[test]
    fn attach_hashes_once_and_requires_equal_content() {
        let mut gone = full();
        gone.gone = Some(10);
        let mut libs = [lib(1, "/X", &[("old.png", gone)])];
        let disk = FakeDisk::default().with("/X/n.png", 10, 8);
        assert!(!attach_by_content(
            &mut libs,
            0,
            "n.png",
            10,
            &disk,
            Path::new("/X/n.png"),
            NOW
        ));
        assert_eq!(libs[0].items["old.png"].gone, Some(10));
        assert!(!libs[0].items.contains_key("n.png"));
    }

    fn gone_rec(tags: &[&str], h: u8, size: u64, at: i64) -> Record {
        Record {
            t: 3,
            tags: tags.iter().map(|s| s.to_string()).collect(),
            fp: Some(Fingerprint {
                size,
                mtime_ms: 1,
                b3: [h; 16],
            }),
            gone: Some(at),
            ..Default::default()
        }
    }

    #[test]
    fn move_onto_gone_key_keeps_gone_record_findable() {
        let mut libs = [lib(
            1,
            "/X",
            &[
                ("a.png", tagged(1, &["甲"])),
                ("b.png", gone_rec(&["乙"], 9, 20, 77)),
            ],
        )];
        let touched = apply(
            &mut libs,
            &[mv("/X/a.png", "/X/b.png")],
            NOW,
            &FakeDisk::default(),
        );
        let it = &libs[0].items;
        assert_eq!(it["b.png"].tags, vec!["甲"]);
        assert!(it["b.png"].gone.is_none());
        assert_eq!(it["b.png~gone-77"].tags, vec!["乙"]);
        assert_eq!(it["b.png~gone-77"].gone, Some(77));
        assert_eq!(it["b.png~gone-77"].t, 3);
        assert!(touched.contains(&(LibraryId(1), "b.png~gone-77".into())));
        // 之后从库外带着 b 的内容进来，能认回
        let disk = FakeDisk::default().with("/X/c.png", 20, 9);
        apply(&mut libs, &[mv("/o/x.png", "/X/c.png")], NOW + 1, &disk);
        assert_eq!(libs[0].items["c.png"].tags, vec!["乙"]);
    }

    #[test]
    fn alt_key_gets_numeric_suffix_when_taken() {
        let mut libs = [lib(
            1,
            "/X",
            &[
                ("a.png", tagged(1, &["甲"])),
                ("b.png", gone_rec(&["乙"], 9, 20, 77)),
                ("b.png~gone-77", gone_rec(&["丙"], 8, 20, 77)),
            ],
        )];
        apply(
            &mut libs,
            &[mv("/X/a.png", "/X/b.png")],
            NOW,
            &FakeDisk::default(),
        );
        assert_eq!(libs[0].items["b.png~gone-77-2"].tags, vec!["乙"]);
        assert_eq!(libs[0].items["b.png~gone-77"].tags, vec!["丙"]);
    }

    #[test]
    fn gone_without_fp_may_be_overwritten() {
        let mut g = tagged(3, &["乙"]);
        g.gone = Some(77);
        let mut libs = [lib(1, "/X", &[("a.png", tagged(1, &["甲"])), ("b.png", g)])];
        apply(
            &mut libs,
            &[mv("/X/a.png", "/X/b.png")],
            NOW,
            &FakeDisk::default(),
        );
        assert_eq!(libs[0].items.len(), 2);
        assert_eq!(libs[0].items["b.png"].tags, vec!["甲"]);
    }

    #[test]
    fn copy_onto_gone_key_keeps_gone_record() {
        let mut libs = [lib(
            1,
            "/X",
            &[("a.png", full()), ("b.png", gone_rec(&["乙"], 9, 20, 77))],
        )];
        let d = FakeDisk::default();
        let cp = Change::Copied {
            from: "/X/a.png".into(),
            to: "/X/b.png".into(),
        };
        apply(&mut libs, &[cp.clone()], NOW, &d);
        assert_eq!(libs[0].items["b.png"].tags, vec!["a"]);
        assert_eq!(libs[0].items["b.png~gone-77"].tags, vec!["乙"]);
        let snap = libs[0].items.clone();
        assert!(apply(&mut libs, &[cp], NOW + 1, &d).is_empty());
        assert_eq!(libs[0].items, snap);
    }

    #[test]
    fn appeared_unmatched_size_on_gone_key_keeps_it_and_attaches_other() {
        // b.png 上的离开项大小对不上；另有离开项 old.png 内容吻合 -> 挂到 b.png，b 的旧项改存别名
        let mut libs = [lib(
            1,
            "/X",
            &[
                ("b.png", gone_rec(&["乙"], 9, 20, 77)),
                ("old.png", gone_rec(&["丁"], 5, 10, 66)),
            ],
        )];
        let disk = FakeDisk::default().with("/X/b.png", 10, 5);
        let ap = Change::Appeared {
            path: "/X/b.png".into(),
            restored: false,
        };
        apply(&mut libs, &[ap.clone()], NOW, &disk);
        let it = &libs[0].items;
        assert_eq!(it["b.png"].tags, vec!["丁"]);
        assert_eq!(it["b.png~gone-77"].tags, vec!["乙"]);
        assert!(it["old.png"].is_clear());
        let snap = it.clone();
        assert!(apply(&mut libs, &[ap], NOW + 1, &disk).is_empty());
        assert_eq!(libs[0].items, snap);
        // 没有可挂的候选时，b.png 上的离开项原样保留
        let mut libs = [lib(1, "/X", &[("b.png", gone_rec(&["乙"], 9, 20, 77))])];
        let disk = FakeDisk::default().with("/X/b.png", 10, 5);
        let ap = Change::Appeared {
            path: "/X/b.png".into(),
            restored: false,
        };
        assert!(apply(&mut libs, &[ap], NOW, &disk).is_empty());
        assert_eq!(libs[0].items["b.png"].gone, Some(77));
    }

    #[test]
    fn idempotent_replaced_appeared_derived_and_move_in() {
        let d = FakeDisk::default()
            .with("/Y/new.png", 10, 7)
            .with("/X/r.png", 10, 7);
        let mut g = full();
        g.gone = Some(10);
        let mut libs = [
            lib(
                1,
                "/X",
                &[("a.png", full()), ("r.png", g.clone()), ("old.png", g)],
            ),
            lib(2, "/Y", &[]),
        ];
        let changes = [
            Change::Replaced {
                path: "/X/a.png".into(),
            },
            Change::Derived {
                from: "/X/a.png".into(),
                to: "/Y/d.png".into(),
            },
            Change::Appeared {
                path: "/X/r.png".into(),
                restored: true,
            },
            mv("/o/x.png", "/Y/new.png"),
        ];
        assert!(!apply(&mut libs, &changes, NOW, &d).is_empty());
        let snap: Vec<_> = libs.iter().map(|l| l.items.clone()).collect();
        assert!(apply(&mut libs, &changes, NOW + 9, &d).is_empty());
        let after: Vec<_> = libs.iter().map(|l| l.items.clone()).collect();
        assert_eq!(snap, after);
    }
}
