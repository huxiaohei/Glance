//! 素材库路径规则：规范化、包含判断、登记检查与收集箱。

use serde::Serialize;
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "code", rename_all = "camelCase")]
pub enum LibError {
    Nested { name: String },
    Forbidden,
    NotFound,
    NotWritable,
    AlreadyAdded,
    Unavailable,
}

/// macOS 规范化，Windows 原样（与 `canonical_dest` 一致）。
pub fn norm(p: &Path) -> Result<PathBuf, LibError> {
    crate::fileops::commands::canonical_dest(p.to_path_buf()).map_err(|_| LibError::NotFound)
}

fn comp_eq(a: Component, b: Component) -> bool {
    if cfg!(windows) {
        a.as_os_str().to_string_lossy().to_lowercase()
            == b.as_os_str().to_string_lossy().to_lowercase()
    } else {
        a == b
    }
}

/// 按组件判断 `p` 是否在 `root` 之内；Windows 上不分大小写；`root` 自身也算。
pub fn contains(root: &Path, p: &Path) -> bool {
    let mut pc = p.components();
    root.components()
        .all(|r| pc.next().is_some_and(|c| comp_eq(r, c)))
}

#[cfg(not(windows))]
const SYSTEM_DIRS: &[&str] = &[
    "/System",
    "/Library",
    "/Applications",
    "/usr",
    "/bin",
    "/sbin",
    "/private",
];
#[cfg(windows)]
const SYSTEM_DIRS: &[&str] = &[
    "C:\\Windows",
    "C:\\Program Files",
    "C:\\Program Files (x86)",
    "C:\\ProgramData",
];

/// 不能登记的目录：用户主目录、系统目录与应用自己的配置、缓存目录（`extra`）。
pub fn forbidden(home: &Path, extra: &[PathBuf]) -> Vec<PathBuf> {
    let mut v = vec![home.to_path_buf()];
    v.extend(SYSTEM_DIRS.iter().map(PathBuf::from));
    v.extend(extra.iter().cloned());
    v
}

/// `forbidden` 的排布：第 0 项是主目录，随后是系统目录，其余是 `extra`。
pub fn check_new(path: &Path, existing: &[PathBuf], forbidden: &[PathBuf]) -> Result<(), LibError> {
    let n_sys = SYSTEM_DIRS.len();
    let bad = path.parent().is_none()
        || forbidden.iter().enumerate().any(|(i, f)| match i {
            0 => contains(f, path) && contains(path, f),
            i if i <= n_sys => contains(f, path),
            _ => contains(f, path) || contains(path, f),
        });
    if bad {
        return Err(LibError::Forbidden);
    }
    if existing
        .iter()
        .any(|e| contains(e, path) && contains(path, e))
    {
        return Err(LibError::AlreadyAdded);
    }
    if let Some(e) = existing
        .iter()
        .find(|e| contains(e, path) || contains(path, e))
    {
        let name = e
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        return Err(LibError::Nested { name });
    }
    Ok(())
}

/// 在素材库根目录下建收集箱；已存在即返回，不记撤销。
pub fn ensure_inbox(root: &Path, name: &str) -> std::io::Result<PathBuf> {
    let bad = name.is_empty()
        || name == "."
        || name == ".."
        || name.contains(['/', '\\'])
        || name.contains("..");
    if bad {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "invalid inbox name",
        ));
    }
    let dir = root.join(name);
    match std::fs::create_dir(&dir) {
        Ok(()) => Ok(dir),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(dir),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    #[test]
    fn contains_is_component_wise() {
        assert!(contains(Path::new("/a/lib"), Path::new("/a/lib/x.png")));
        assert!(contains(Path::new("/a/lib"), Path::new("/a/lib")));
        assert!(!contains(
            Path::new("/a/lib"),
            Path::new("/a/library/x.png")
        ));
    }

    #[test]
    fn check_new_rejects_nesting_both_ways() {
        let ex = [p("/a/lib")];
        assert_eq!(
            check_new(&p("/a/lib/sub"), &ex, &[]),
            Err(LibError::Nested { name: "lib".into() })
        );
        assert_eq!(
            check_new(&p("/a"), &ex, &[]),
            Err(LibError::Nested { name: "lib".into() })
        );
        assert_eq!(
            check_new(&p("/a/lib"), &ex, &[]),
            Err(LibError::AlreadyAdded)
        );
        assert_eq!(check_new(&p("/a/other"), &ex, &[]), Ok(()));
    }

    #[test]
    #[cfg(not(windows))]
    fn check_new_rejects_home_root_and_system() {
        let f = forbidden(Path::new("/Users/me"), &[]);
        assert_eq!(
            check_new(&p("/Users/me"), &[], &f),
            Err(LibError::Forbidden)
        );
        assert_eq!(check_new(&p("/"), &[], &f), Err(LibError::Forbidden));
        assert_eq!(
            check_new(&p("/System/x"), &[], &f),
            Err(LibError::Forbidden)
        );
        assert_eq!(check_new(&p("/usr"), &[], &f), Err(LibError::Forbidden));
        assert_eq!(check_new(&p("/Users/me/Pictures"), &[], &f), Ok(()));
        assert_eq!(check_new(&p("/Users"), &[], &f), Ok(()));
    }

    #[test]
    fn check_new_rejects_app_dirs() {
        let f = forbidden(Path::new("/h"), &[p("/cfg/glance")]);
        assert_eq!(
            check_new(&p("/cfg/glance"), &[], &f),
            Err(LibError::Forbidden)
        );
        assert_eq!(
            check_new(&p("/cfg/glance/c"), &[], &f),
            Err(LibError::Forbidden)
        );
        assert_eq!(check_new(&p("/cfg"), &[], &f), Err(LibError::Forbidden));
        assert_eq!(check_new(&p("/cfg2"), &[], &f), Ok(()));
    }

    #[test]
    fn ensure_inbox_creates_once() {
        let tmp = tempfile::tempdir().unwrap();
        let d = ensure_inbox(tmp.path(), "_inbox").unwrap();
        assert!(d.is_dir());
        std::fs::write(d.join("keep.txt"), b"x").unwrap();
        assert_eq!(ensure_inbox(tmp.path(), "_inbox").unwrap(), d);
        assert!(d.join("keep.txt").exists());
        assert!(ensure_inbox(tmp.path(), "a/b").is_err());
        assert!(ensure_inbox(tmp.path(), "..").is_err());
        assert!(ensure_inbox(tmp.path(), "").is_err());
    }
}
