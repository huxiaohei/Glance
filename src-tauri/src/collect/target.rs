//! 把 `{素材库 uid, 相对目录}` 解析成库内的安全绝对目录（只读，不写任何东西）。

use super::proto::ErrCode;
use crate::catalog::scan::IGNORED_DIRS;
use crate::library::list::{ListFile, load_checked};
use crate::library::paths;
use crate::library::state::{GLANCE_DIR, lib_name};
use crate::library::store::{self, Probe};
use serde::Serialize;
use std::path::{Path, PathBuf};

const MAX_DIRS: usize = 2000;
/// 名字的 UTF-8 字节合计上限：应答单条不能超过 1 MiB，留出 JSON 引号、逗号与转义的余量。
const MAX_DIRS_BYTES: usize = 900 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub lib_uid: String,
    pub lib_root: PathBuf,
    pub dir: PathBuf,
    /// `"库名"` 或 `"库名 / rel"`。
    pub place: String,
}

pub fn inbox_name(list: &ListFile, zh: bool) -> String {
    if list.inbox.is_empty() {
        if zh { "收集箱" } else { "Inbox" }.to_string()
    } else {
        list.inbox.clone()
    }
}

pub fn load_list(config_dir: &Path) -> Result<ListFile, ErrCode> {
    match load_checked(config_dir) {
        Some(l) if !l.libraries.is_empty() => Ok(l),
        _ => Err(ErrCode::NoLibrary),
    }
}

/// 单段**新建**文件夹名：Windows 与 macOS 都能建、且 Glance 扫描得到的名字。
/// 只管还不存在、要新建的段；磁盘上已有的文件夹不过这一关。
/// 要与扩展 `extension/src/content/panelModel.ts` 的 `validFolderName` 保持同步。
fn seg_ok(seg: &str) -> bool {
    if seg.is_empty() || seg == "." || seg == ".." {
        return false;
    }
    // 点开头的文件夹 Glance 扫描时跳过，收进去等于找不到；控制字符在 Windows 上建不出来。
    if seg.starts_with('.') || seg.chars().any(|c| c <= '\u{1f}' || c == '\u{7f}') {
        return false;
    }
    if seg.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
        return false;
    }
    if seg.ends_with(['.', ' ']) {
        return false;
    }
    // 保留名带扩展名也算（`com1.txt`），不分大小写。
    let stem = seg.split('.').next().unwrap_or("");
    let up = stem.to_ascii_uppercase();
    let reserved = matches!(up.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((up.starts_with("COM") || up.starts_with("LPT"))
            && up.len() == 4
            && matches!(up.as_bytes()[3], b'1'..=b'9'));
    // 扫描会跳过这些名字，收进去的图在 Glance 里永远看不到。
    !reserved && !IGNORED_DIRS.contains(&seg)
}

fn rel_ok(rel: &str) -> bool {
    if rel.is_empty() {
        return true;
    }
    if !store::valid_key(rel) || rel.contains(':') {
        return false;
    }
    // Windows 会把 `.glance.`、`.glance ` 当成 `.glance`；大小写在 macOS 与 Windows 上也不分。
    let first = rel.split('/').next().unwrap_or("");
    !first
        .trim_end_matches(['.', ' '])
        .eq_ignore_ascii_case(GLANCE_DIR)
}

/// 从库根往下，第一个不是目录的段起（含它）都是要新建的，必须过 `seg_ok`。
/// 用 `symlink_metadata`，符号链接不算已有目录，不会借它跳出库。
fn new_segs_ok(root: &Path, rel: &str) -> bool {
    let mut d = root.to_path_buf();
    let mut creating = false;
    for seg in rel.split('/').filter(|s| !s.is_empty()) {
        d.push(seg);
        if !creating && !std::fs::symlink_metadata(&d).is_ok_and(|m| m.is_dir()) {
            creating = true;
        }
        if creating && !seg_ok(seg) {
            return false;
        }
    }
    true
}

pub fn collect_target(
    list: &ListFile,
    zh: bool,
    lib: Option<&str>,
    rel: &str,
) -> Result<Target, ErrCode> {
    if list.libraries.is_empty() {
        return Err(ErrCode::NoLibrary);
    }
    let (uid, rel) = match lib {
        Some(u) => (u.to_string(), rel.to_string()),
        None => (
            list.default.clone().ok_or(ErrCode::NoLibrary)?,
            inbox_name(list, zh),
        ),
    };
    let entry = list
        .libraries
        .iter()
        .find(|e| e.uid == uid)
        .ok_or(if lib.is_some() {
            ErrCode::BadTarget
        } else {
            ErrCode::NoLibrary
        })?;
    if !rel_ok(&rel) {
        return Err(ErrCode::BadTarget);
    }
    let root = PathBuf::from(&entry.path);
    let dir = if rel.is_empty() {
        root.clone()
    } else {
        let mut d = root.clone();
        for seg in rel.split('/') {
            d.push(seg);
        }
        d
    };
    if !paths::contains(&root, &dir) {
        return Err(ErrCode::BadTarget);
    }
    // 收集箱名由 `valid_inbox_name` 管；其余目标里，还不存在的段才要过 `seg_ok`。
    if lib.is_some() && !new_segs_ok(&root, &rel) {
        return Err(ErrCode::BadTarget);
    }
    if !root.is_dir() {
        return Err(ErrCode::LibraryOffline);
    }
    if store::probe(&root.join(GLANCE_DIR)) == Probe::ReadOnly {
        return Err(ErrCode::LibraryReadOnly);
    }
    let name = lib_name(&root);
    let place = if rel.is_empty() {
        name
    } else {
        format!("{name} / {rel}")
    };
    Ok(Target {
        lib_uid: uid,
        lib_root: root,
        dir,
        place,
    })
}

/// 一层子文件夹名：略过 `.` 开头，按名字排序，最多 2000 个，名字按 JSON 转义后的长度（含引号与逗号）合计不超过 900 KiB，
/// 免得应答超过 `MAX_REPLY`。
pub fn list_dirs(dir: &Path) -> Vec<String> {
    list_dirs_within(dir, MAX_DIRS, MAX_DIRS_BYTES)
}

/// 名字写进 JSON 数组后占的字节（引号、转义、逗号都算）。
fn json_len(name: &str) -> usize {
    serde_json::to_string(name).map_or(name.len() * 6 + 3, |j| j.len() + 1)
}

fn list_dirs_within(dir: &Path, max: usize, max_bytes: usize) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v: Vec<String> = rd
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.starts_with('.'))
        .collect();
    v.sort();
    v.truncate(max);
    let mut total = 0;
    let keep = v
        .iter()
        .take_while(|n| {
            total += json_len(n);
            total <= max_bytes
        })
        .count();
    v.truncate(keep);
    v
}

const MAX_TREE: usize = 2000;
const MAX_TREE_DEPTH: u32 = 8;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TreeDir {
    pub rel: String,
    pub name: String,
    /// 库根下第一层为 0。
    pub depth: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TreeList {
    pub dirs: Vec<TreeDir>,
    pub truncated: bool,
}

/// 整棵目录树（先序、同层按名字排序），最多 2000 个、深 8 层、JSON 合计不超过 900 KiB；
/// 略过 `.` 开头与扫描会跳过的文件夹名，不跟随符号链接。
pub fn list_tree(root: &Path) -> TreeList {
    list_tree_within(root, MAX_TREE, MAX_TREE_DEPTH, MAX_DIRS_BYTES)
}

struct TreeWalk {
    max: usize,
    max_depth: u32,
    max_bytes: usize,
    bytes: usize,
    out: TreeList,
}

impl TreeWalk {
    /// 返回 false 表示已触顶，调用方应停止。
    fn walk(&mut self, dir: &Path, rel: &str, depth: u32) -> bool {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return true;
        };
        let mut names: Vec<String> = rd
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| !n.starts_with('.') && !IGNORED_DIRS.contains(&n.as_str()))
            .collect();
        names.sort();
        for name in names {
            if depth > self.max_depth {
                self.out.truncated = true;
                return true;
            }
            let rel = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            let item = TreeDir {
                rel: rel.clone(),
                name,
                depth,
            };
            let len = serde_json::to_string(&item).map_or(rel.len() * 12 + 64, |j| j.len() + 1);
            if self.out.dirs.len() >= self.max || self.bytes + len > self.max_bytes {
                self.out.truncated = true;
                return false;
            }
            self.bytes += len;
            let path = dir.join(&item.name);
            self.out.dirs.push(item);
            if !self.walk(&path, &rel, depth + 1) {
                return false;
            }
        }
        true
    }
}

fn list_tree_within(root: &Path, max: usize, max_depth: u32, max_bytes: usize) -> TreeList {
    let mut w = TreeWalk {
        max,
        max_depth,
        max_bytes,
        bytes: 0,
        out: TreeList {
            dirs: Vec::new(),
            truncated: false,
        },
    };
    w.walk(root, "", 0);
    w.out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::list::ListEntry;
    use std::fs;

    fn list_for(root: &Path) -> ListFile {
        ListFile {
            libraries: vec![ListEntry {
                path: root.to_string_lossy().into_owned(),
                uid: "u".into(),
                count: None,
                ..Default::default()
            }],
            default: Some("u".into()),
            inbox: String::new(),
            inbox_card: None,
        }
    }

    fn setup() -> (tempfile::TempDir, PathBuf, ListFile) {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("素材");
        fs::create_dir(&root).unwrap();
        let l = list_for(&root);
        (t, root, l)
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn no_libraries_is_no_library() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(load_list(t.path()).unwrap_err(), ErrCode::NoLibrary);
        let l = ListFile::default();
        assert_eq!(
            collect_target(&l, true, None, "").unwrap_err(),
            ErrCode::NoLibrary
        );
    }

    #[test]
    fn unreadable_list_is_no_library() {
        let t = tempfile::tempdir().unwrap();
        fs::write(t.path().join("libraries.json"), "{").unwrap();
        assert_eq!(load_list(t.path()).unwrap_err(), ErrCode::NoLibrary);
    }

    #[test]
    fn default_inbox_zh_and_en() {
        let (_t, root, l) = setup();
        let z = collect_target(&l, true, None, "").unwrap();
        assert_eq!(z.dir, root.join("收集箱"));
        assert_eq!(z.place, "素材 / 收集箱");
        assert_eq!(z.lib_uid, "u");
        let e = collect_target(&l, false, None, "").unwrap();
        assert_eq!(e.dir, root.join("Inbox"));
        assert_eq!(e.place, "素材 / Inbox");
    }

    #[test]
    fn no_default_is_no_library() {
        let (_t, _r, mut l) = setup();
        l.default = None;
        assert_eq!(
            collect_target(&l, true, None, "").unwrap_err(),
            ErrCode::NoLibrary
        );
    }

    #[test]
    fn bad_rel_rejected() {
        let (_t, _r, l) = setup();
        for rel in [
            "..",
            "a/../b",
            "/abs",
            "C:/x",
            "a\\b",
            ".glance",
            ".glance/x",
            ".GLANCE",
            ".Glance/x",
            ".glance.",
            ".glance /x",
            "a:s",
        ] {
            assert_eq!(
                collect_target(&l, true, Some("u"), rel).unwrap_err(),
                ErrCode::BadTarget,
                "{rel}"
            );
        }
        assert_eq!(
            collect_target(&l, true, Some("nope"), "").unwrap_err(),
            ErrCode::BadTarget
        );
    }

    #[test]
    fn inbox_named_glance_rejected() {
        let (_t, _r, mut l) = setup();
        l.inbox = ".glance".into();
        assert_eq!(
            collect_target(&l, true, None, "").unwrap_err(),
            ErrCode::BadTarget
        );
    }

    #[test]
    fn root_missing_is_offline() {
        let (_t, root, l) = setup();
        fs::remove_dir(&root).unwrap();
        assert_eq!(
            collect_target(&l, true, Some("u"), "").unwrap_err(),
            ErrCode::LibraryOffline
        );
    }

    #[test]
    fn newer_format_is_read_only() {
        let (_t, root, l) = setup();
        fs::create_dir(root.join(".glance")).unwrap();
        fs::write(
            root.join(".glance/annotations.json"),
            r#"{"format":99,"uid":"u","items":{}}"#,
        )
        .unwrap();
        assert_eq!(
            collect_target(&l, true, Some("u"), "").unwrap_err(),
            ErrCode::LibraryReadOnly
        );
    }

    #[test]
    fn broken_annotations_read_only_without_rename() {
        let (_t, root, l) = setup();
        let g = root.join(".glance");
        fs::create_dir(&g).unwrap();
        fs::write(g.join("annotations.json"), "{broken").unwrap();
        let before = names(&g);
        assert_eq!(
            collect_target(&l, true, Some("u"), "").unwrap_err(),
            ErrCode::LibraryReadOnly
        );
        assert_eq!(names(&g), before);
        assert_eq!(fs::read(g.join("annotations.json")).unwrap(), b"{broken");
    }

    #[test]
    fn fresh_library_writable() {
        let (_t, _r, l) = setup();
        assert!(collect_target(&l, true, Some("u"), "").is_ok());
    }

    #[test]
    fn rel_rejects_bad_folder_names() {
        let (_t, _r, l) = setup();
        for rel in [
            "a*b",
            "a?",
            "a\"b",
            "a<b",
            "a>b",
            "a|b",
            "a\\b",
            "CON",
            "x/com1.txt",
            "Lpt9",
            "a.",
            "a ",
            "node_modules",
            "x/node_modules",
        ] {
            assert_eq!(
                collect_target(&l, true, Some("u"), rel).unwrap_err(),
                ErrCode::BadTarget,
                "{rel}"
            );
        }
        for rel in ["运营商业化/谷歌商店", "CONx", "a.b"] {
            assert!(collect_target(&l, true, Some("u"), rel).is_ok(), "{rel}");
        }
    }

    #[test]
    fn new_segments_reject_dot_prefix_and_control_chars() {
        let (_t, _r, l) = setup();
        for rel in [".xxx", "a/.b", "a\u{1}b", "a\u{7f}", "a\tb", "a\u{0}"] {
            assert_eq!(
                collect_target(&l, true, Some("u"), rel).unwrap_err(),
                ErrCode::BadTarget,
                "{rel:?}"
            );
        }
    }

    #[test]
    fn existing_dirs_skip_new_name_rules() {
        let (_t, root, l) = setup();
        // 名字里的特殊字符在 Windows 上建不出来，只在非 Windows 上造。
        let mut names = vec!["CON", "a.", "node_modules"];
        if cfg!(unix) {
            names.extend(["What?", "\"精选\"", "b ", "x|y"]);
        } else {
            names.retain(|n| !n.ends_with('.') && *n != "CON");
        }
        for n in &names {
            fs::create_dir(root.join(n)).unwrap();
            let t = collect_target(&l, true, Some("u"), n).unwrap();
            assert_eq!(t.dir, root.join(n), "{n}");
        }
        // 已有的段不过关，其下新建的段仍要过。
        if cfg!(unix) {
            assert!(collect_target(&l, true, Some("u"), "What?/新").is_ok());
            assert_eq!(
                collect_target(&l, true, Some("u"), "What?/new?").unwrap_err(),
                ErrCode::BadTarget
            );
            // 不存在时同名被拒。
            assert_eq!(
                collect_target(&l, true, Some("u"), "Nope?").unwrap_err(),
                ErrCode::BadTarget
            );
            assert_eq!(
                collect_target(&l, true, Some("u"), "zz.").unwrap_err(),
                ErrCode::BadTarget
            );
        }
        assert_eq!(
            collect_target(&l, true, Some("u"), "a/..").unwrap_err(),
            ErrCode::BadTarget
        );
    }

    #[test]
    fn inbox_name_skips_new_name_rules() {
        let (_t, root, mut l) = setup();
        l.inbox = "inbox.".into();
        let t = collect_target(&l, true, None, "").unwrap();
        assert_eq!(t.dir, root.join("inbox."));
        l.inbox = "CON".into();
        assert!(collect_target(&l, true, None, "").is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn symlink_segment_is_not_existing_dir() {
        let (t, root, l) = setup();
        let outside = t.path().join("outside");
        fs::create_dir(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("What?")).unwrap();
        assert_eq!(
            collect_target(&l, true, Some("u"), "What?").unwrap_err(),
            ErrCode::BadTarget
        );
    }

    #[test]
    fn nested_rel_ok() {
        let (_t, root, l) = setup();
        let t = collect_target(&l, true, Some("u"), "角色/草图").unwrap();
        assert_eq!(t.dir, root.join("角色").join("草图"));
        assert_eq!(t.place, "素材 / 角色/草图");
        let r = collect_target(&l, true, Some("u"), "").unwrap();
        assert_eq!(r.dir, root);
        assert_eq!(r.place, "素材");
    }

    #[test]
    fn tree_preorder_sorted_with_depth() {
        let t = tempfile::tempdir().unwrap();
        for d in ["b", "a/x", "a/y", ".hidden", "node_modules"] {
            fs::create_dir_all(t.path().join(d)).unwrap();
        }
        let got = list_tree(t.path());
        let rels: Vec<&str> = got.dirs.iter().map(|d| d.rel.as_str()).collect();
        assert_eq!(rels, ["a", "a/x", "a/y", "b"]);
        let depths: Vec<u32> = got.dirs.iter().map(|d| d.depth).collect();
        assert_eq!(depths, [0, 1, 1, 0]);
        assert_eq!(got.dirs[1].name, "x");
        assert!(!got.truncated);
    }

    #[test]
    fn tree_caps_count_depth_and_bytes() {
        let t = tempfile::tempdir().unwrap();
        for d in ["a", "b", "c", "d", "e"] {
            fs::create_dir(t.path().join(d)).unwrap();
        }
        let got = list_tree_within(t.path(), 3, 8, usize::MAX);
        assert_eq!(got.dirs.len(), 3);
        assert!(got.truncated);
        let got = list_tree_within(t.path(), 100, 8, 60);
        assert!(got.dirs.len() < 5);
        assert!(got.truncated);

        let n = tempfile::tempdir().unwrap();
        let deep: PathBuf = (0..10).map(|i| format!("d{i}")).collect();
        fs::create_dir_all(n.path().join(deep)).unwrap();
        let got = list_tree_within(n.path(), 100, 8, usize::MAX);
        assert_eq!(got.dirs.iter().map(|d| d.depth).max(), Some(8));
        assert_eq!(got.dirs.len(), 9);
        assert!(got.truncated);
        let got = list_tree_within(n.path(), 100, 9, usize::MAX);
        assert_eq!(got.dirs.len(), 10);
        assert!(!got.truncated);
    }

    #[test]
    fn tree_empty_library() {
        let t = tempfile::tempdir().unwrap();
        let got = list_tree(t.path());
        assert!(got.dirs.is_empty());
        assert!(!got.truncated);
    }

    #[cfg(unix)]
    #[test]
    fn tree_does_not_follow_symlinks() {
        let t = tempfile::tempdir().unwrap();
        fs::create_dir(t.path().join("real")).unwrap();
        std::os::unix::fs::symlink(t.path().join("real"), t.path().join("link")).unwrap();
        let got = list_tree(t.path());
        assert_eq!(got.dirs.len(), 1);
        assert_eq!(got.dirs[0].rel, "real");
    }

    #[test]
    fn list_dirs_skips_hidden() {
        let t = tempfile::tempdir().unwrap();
        fs::create_dir(t.path().join("a")).unwrap();
        fs::create_dir(t.path().join(".glance")).unwrap();
        fs::create_dir(t.path().join(".x")).unwrap();
        fs::write(t.path().join("f.png"), b"x").unwrap();
        assert_eq!(list_dirs(t.path()), vec!["a".to_string()]);
    }

    #[test]
    fn list_dirs_capped_by_bytes() {
        let t = tempfile::tempdir().unwrap();
        // 每个名字 200 字节（UTF-8），1000 个共约 195 KiB，未超预算
        for i in 0..1000 {
            fs::create_dir(t.path().join(format!("{i:04}{}", "a".repeat(196)))).unwrap();
        }
        assert_eq!(list_dirs(t.path()).len(), 1000);
        // 每个名字 200 字节，加引号与逗号共 203
        let n: usize = list_dirs_within(t.path(), 2000, 50 * 203)
            .iter()
            .map(|s| json_len(s))
            .sum();
        assert!(n <= 50 * 203, "{n}");
        assert_eq!(list_dirs_within(t.path(), 2000, 50 * 203).len(), 50);
    }

    #[cfg(unix)]
    #[test]
    fn list_dirs_budget_counts_json_escapes() {
        let t = tempfile::tempdir().unwrap();
        // 引号与控制字符转义后每个字符占 2 到 6 字节（文件名里允许这些字符的平台上才建得出来）
        let mut made = 0;
        for i in 0..40 {
            let name = format!("{i:02}\"\u{1}\u{2}\u{3}\"\"");
            if fs::create_dir(t.path().join(&name)).is_ok() {
                made += 1;
            }
        }
        assert!(made > 0);
        let budget = 20 * json_len("00\"\u{1}\u{2}\u{3}\"\"");
        let got = list_dirs_within(t.path(), 2000, budget);
        let escaped = serde_json::to_string(&got).unwrap().len();
        assert!(escaped <= budget + 2, "{escaped} > {budget}");
        assert!(got.len() <= 20);
        assert!(got.len() < made, "按原始字节算会多放进来");
    }

    #[test]
    fn list_dirs_byte_budget_is_900_kib() {
        assert_eq!(MAX_DIRS_BYTES, 900 * 1024);
    }
}
