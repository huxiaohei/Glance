//! 粘贴后撤销：会把测试自己粘贴出来的 3 个文件放进系统废纸篓，只在显式指定 `--ignored` 时运行。
//! 只处理自己在用户目录下新建的临时目录里的文件。

use glance_lib::fileops::ops;
use glance_lib::fileops::undo::Step;
use std::path::Path;

fn scratch_dir(prefix: &str) -> tempfile::TempDir {
    let home = dirs::home_dir().expect("home dir");
    tempfile::Builder::new()
        .prefix(prefix)
        .tempdir_in(home)
        .unwrap()
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

#[test]
#[ignore]
fn paste_then_undo_removes_the_pasted_files() {
    let src = scratch_dir(".glance-test-src-");
    let dest = scratch_dir(".glance-test-dest-");
    let sources: Vec<_> = ["一.png", "b.JPG", "c.webp"]
        .iter()
        .map(|n| {
            let p = src.path().join(n);
            std::fs::write(&p, n.as_bytes()).unwrap();
            p
        })
        .collect();

    let out = ops::paste_files(&sources, dest.path());
    assert!(out.items.iter().all(Result::is_ok), "{:?}", out.items);
    assert_eq!(names(dest.path()), vec!["b.JPG", "c.webp", "一.png"]);
    assert_eq!(out.steps.len(), 3);
    assert!(out.steps.iter().all(|s| matches!(s, Step::Trash(_))));

    let undone = ops::undo(&out.steps);
    assert!(undone.failed.is_empty(), "{:?}", undone.failed);
    assert_eq!(undone.done, 3);
    assert!(names(dest.path()).is_empty());
    for p in &sources {
        assert!(p.exists(), "{}", p.display());
    }
    drop(src);
    drop(dest);
}
