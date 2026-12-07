//! 把 `{素材库 uid, 相对目录}` 解析成库内的安全绝对目录（只读，不写任何东西）。

use super::proto::ErrCode;
use crate::library::list::{ListFile, load_checked};
use crate::library::paths;
use crate::library::state::{GLANCE_DIR, lib_name};
use crate::library::store::{self, Probe};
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
