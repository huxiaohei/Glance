//! 粘贴剪贴板里的图片到目录。主体 `paste_into` 不依赖 Tauri 状态，命令只是薄壳。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

use super::commands::{Dest, resolve_dest};
use super::edit_save::write_new;
use super::fsx::FsError;
use super::ops;
use super::undo::{OpKind, Step, UndoLog};
use crate::catalog::reconcile::FsHint;
use crate::catalog::registry::{FileId, Registry};
use crate::catalog::scan::is_image_path;
use crate::catalog::session::Sessions;
use crate::clip::{self, ClipContent, ClipImage, ClipSource, SystemClip};
use crate::system::CLIPBOARD_MAX_PIXELS;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PasteTarget {
    Dir { dir: String },   // 相对会话根，"" = 根；网格用
    Beside { id: u32 },    // 这张图所在的目录；单张视图用
    Path { path: String }, // 系统“选文件夹”对话框给出的目录；只用于“另存到其他位置”
}

#[derive(Serialize, Debug, PartialEq, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub enum PasteSource {
    Files,
    Image,
    None,
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PasteFailure {
    pub name: String, // 只有文件名，不是路径
    pub code: FsError,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PasteReport {
    pub source: PasteSource,
    pub ids: Vec<u32>, // 新文件的 FileId，按粘贴顺序
    pub ignored: u32,  // 剪贴板里被忽略的项数
    pub failed: Vec<PasteFailure>,
    pub token: Option<u64>,
    pub outside: bool, // 新文件不在当前会话里（另存到别处时）
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum PasteOpen {
    Opened,
    Image,
    None,
}

/// 恰好 `YYYYMMDD_HHMMSS`：8 位 ASCII 数字、下划线、6 位 ASCII 数字。
pub fn valid_stamp(stamp: &str) -> bool {
    let b = stamp.as_bytes();
    b.len() == 15
        && b.iter().enumerate().all(|(i, c)| match i {
            8 => *c == b'_',
            _ => c.is_ascii_digit(),
        })
}

/// 粘贴的结果（不含 Tauri 状态）：新文件路径、被忽略的项数、失败项、撤销步骤与提示。
pub struct Pasted {
    pub source: PasteSource,
    pub paths: Vec<PathBuf>,
    pub ignored: u32,
    pub failed: Vec<PasteFailure>,
    pub steps: Vec<Step>,
    pub hints: Vec<FsHint>,
}

impl Pasted {
    fn none(ignored: u32) -> Self {
        Self {
            source: PasteSource::None,
            paths: Vec::new(),
            ignored,
            failed: Vec::new(),
            steps: Vec::new(),
            hints: Vec::new(),
        }
    }
}

/// 读剪贴板、过滤、落盘。文件列表优先；位图存成 `pasted_<stamp>.png`（重名加 `_2`…）。
/// 不新建目录：`dir` 不是已存在的目录时位图 → `NotFound`，文件 → 每项 `NotFound`。
pub fn paste_into(clip: &mut dyn ClipSource, dir: &Path, stamp: &str) -> Result<Pasted, FsError> {
    if !valid_stamp(stamp) {
        return Err(FsError::InvalidName);
    }
    match clip::read(clip).map_err(|_| FsError::Other)? {
        ClipContent::Empty => Ok(Pasted::none(0)),
        ClipContent::Files(list) => Ok(paste_file_list(&list, dir)),
        ClipContent::Image(img) => paste_image(&img, dir, stamp),
    }
}

fn paste_file_list(list: &[PathBuf], dir: &Path) -> Pasted {
    let (keep, skipped): (Vec<&PathBuf>, Vec<&PathBuf>) = list
        .iter()
        .partition(|p| fs::metadata(p).is_ok_and(|m| m.is_file()) && is_image_path(p));
    let ignored = u32::try_from(skipped.len()).unwrap_or(u32::MAX);
    if keep.is_empty() {
        return Pasted::none(ignored);
    }
    let keep: Vec<PathBuf> = keep.into_iter().cloned().collect();
    let outcome = ops::paste_files(&keep, dir);
    let mut paths = Vec::new();
    let mut failed = Vec::new();
    for (from, result) in keep.iter().zip(outcome.items) {
        match result {
            Ok(to) => paths.push(to),
            Err(code) => failed.push(PasteFailure {
                name: from
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                code,
            }),
        }
    }
    Pasted {
        source: PasteSource::Files,
        paths,
        ignored,
        failed,
        steps: outcome.steps,
        hints: outcome.hints,
    }
}

fn paste_image(img: &ClipImage, dir: &Path, stamp: &str) -> Result<Pasted, FsError> {
    // 上限检查在前：之后才对 rgba 的长度做任何假设。
    if u64::from(img.width) * u64::from(img.height) > CLIPBOARD_MAX_PIXELS {
        return Err(FsError::TooLarge);
    }
    let expected = u64::from(img.width) * u64::from(img.height) * 4;
    if img.rgba.len() as u64 != expected {
        return Err(FsError::Other);
    }
    // write_new 会补建缺的目录；粘贴不建目录。
    if !fs::metadata(dir).is_ok_and(|m| m.is_dir()) {
        return Err(FsError::NotFound);
    }
    let bytes = glance_imaging::encode_png_fast(glance_imaging::RgbaView {
        width: img.width,
        height: img.height,
        data: &img.rgba,
    })
    .map_err(|_| FsError::Other)?;
    let out = write_new(dir, &format!("pasted_{stamp}.png"), &bytes)?;
    Ok(Pasted {
        source: PasteSource::Image,
        steps: vec![Step::Trash(out.path.clone())],
        hints: vec![FsHint::Touched(out.path.clone())],
        paths: vec![out.path],
        ignored: 0,
        failed: Vec::new(),
    })
}

/// 启动页用：文件列表取第一个路径；有位图（含读不出的）→ `Image`；否则 `None`。
pub fn first_file(clip: &mut dyn ClipSource) -> (PasteOpen, Option<PathBuf>) {
    match clip::read(clip) {
        Ok(ClipContent::Files(list)) => match list.into_iter().next() {
            Some(p) => (PasteOpen::Opened, Some(p)),
            None => (PasteOpen::None, None),
        },
        Ok(ClipContent::Image(_)) | Err(_) => (PasteOpen::Image, None),
        Ok(ClipContent::Empty) => (PasteOpen::None, None),
    }
}

/// 这张图所在的目录。登记的路径本来就是会话里的写法，直接用；未登记 → `NotFound`。
pub fn beside_dir(registry: &Registry, id: u32) -> Result<PathBuf, FsError> {
    registry
        .path(FileId(id))
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .ok_or(FsError::NotFound)
}

fn target_dir(
    registry: &Registry,
    sessions: &Sessions,
    target: PasteTarget,
) -> Result<PathBuf, FsError> {
    match target {
        PasteTarget::Dir { dir } => resolve_dest(sessions, &Dest::Dir { dir }).map(|(p, _)| p),
        PasteTarget::Path { path } => resolve_dest(sessions, &Dest::Path { path }).map(|(p, _)| p),
        PasteTarget::Beside { id } => beside_dir(registry, id),
    }
}

#[tauri::command(async)]
pub fn paste(
    target: PasteTarget,
    stamp: String,
    registry: State<'_, Arc<Registry>>,
    sessions: State<'_, Sessions>,
    undo: State<'_, UndoLog>,
) -> Result<PasteReport, FsError> {
    if !valid_stamp(&stamp) {
        return Err(FsError::InvalidName);
    }
    let dir = target_dir(&registry, &sessions, target)?;
    let mut clip = SystemClip::open().ok_or(FsError::Other)?;
    let out = paste_into(&mut clip, &dir, &stamp)?;
    let token = undo.record(OpKind::Paste, out.steps);
    if !out.hints.is_empty() {
        sessions.hint(out.hints);
    }
    let ids = out.paths.iter().map(|p| registry.register(p).0).collect();
    let outside = out.paths.first().is_some_and(|p| !sessions.contains(p));
    Ok(PasteReport {
        source: out.source,
        ids,
        ignored: out.ignored,
        failed: out.failed,
        token,
        outside,
    })
}

#[tauri::command(async)]
pub fn paste_open(app: AppHandle) -> PasteOpen {
    let Some(mut clip) = SystemClip::open() else {
        return PasteOpen::None;
    };
    let (result, path) = first_file(&mut clip);
    if let Some(path) = path {
        crate::shell::submit(&app, path);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::{ClipImage, FakeClip, Unreadable};
    use crate::fileops::undo::Step;
    use std::fs;
    use std::path::{Path, PathBuf};

    const STAMP: &str = "20261127_153012";

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    fn image_clip(img: ClipImage) -> FakeClip {
        FakeClip {
            files: None,
            image: Ok(Some(img)),
        }
    }

    fn files_clip(files: Vec<PathBuf>) -> FakeClip {
        FakeClip {
            files: Some(files),
            image: Ok(None),
        }
    }

    /// 2×2：含一个 alpha = 0 与一个 alpha = 128 的像素。
    fn rgba_2x2() -> ClipImage {
        ClipImage {
            width: 2,
            height: 2,
            rgba: vec![
                255, 0, 0, 255, //
                0, 255, 0, 0, //
                0, 0, 255, 128, //
                10, 20, 30, 255,
            ],
        }
    }

    #[test]
    fn stamp_must_be_exactly_date_underscore_time() {
        assert!(valid_stamp("20261127_153012"));
        for bad in [
            "",
            "20261127153012",
            "20261127_15301",
            "20261127_1530123",
            "2026112７_153012",
            "20261127/153012",
            "../../../x_153012",
            "20261127_15301a",
            "20261127-153012",
        ] {
            assert!(!valid_stamp(bad), "{bad}");
        }
    }

    #[test]
    fn bad_stamp_writes_nothing() {
        let d = tempfile::tempdir().unwrap();
        let mut clip = image_clip(rgba_2x2());
        let r = paste_into(&mut clip, d.path(), "../x");
        assert!(matches!(r, Err(FsError::InvalidName)));
        assert!(names(d.path()).is_empty());
    }

    #[test]
    fn image_is_saved_as_png_named_by_stamp() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path();
        let mut clip = image_clip(rgba_2x2());
        let out = paste_into(&mut clip, dir, STAMP).unwrap();
        assert_eq!(out.paths, vec![dir.join("pasted_20261127_153012.png")]);
        assert_eq!(out.source, PasteSource::Image);
        assert_eq!(out.ignored, 0);
        assert!(out.failed.is_empty());
        let bytes = fs::read(&out.paths[0]).unwrap();
        let back = glance_imaging::decode_rgba(&bytes, 1_000).unwrap();
        assert_eq!((back.width, back.height), (2, 2));
        assert_eq!(back.rgba, rgba_2x2().rgba);
        assert_eq!(out.steps, vec![Step::Trash(out.paths[0].clone())]);
        assert_eq!(out.hints, vec![FsHint::Touched(out.paths[0].clone())]);
        assert_eq!(names(dir), vec!["pasted_20261127_153012.png"]);
    }

    #[test]
    fn pasting_the_same_second_twice_never_overwrites() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path();
        let first = paste_into(&mut image_clip(rgba_2x2()), dir, STAMP).unwrap();
        let first_bytes = fs::read(&first.paths[0]).unwrap();
        let other = ClipImage {
            width: 1,
            height: 1,
            rgba: vec![1, 2, 3, 4],
        };
        let second = paste_into(&mut image_clip(other), dir, STAMP).unwrap();
        assert_eq!(second.paths, vec![dir.join("pasted_20261127_153012_2.png")]);
        assert_eq!(fs::read(&first.paths[0]).unwrap(), first_bytes);
        assert_ne!(fs::read(&second.paths[0]).unwrap(), first_bytes);
    }

    #[test]
    fn oversized_image_is_too_large_and_leaves_nothing() {
        let d = tempfile::tempdir().unwrap();
        let mut clip = image_clip(ClipImage {
            width: 10_001,
            height: 10_000,
            rgba: Vec::new(),
        });
        let r = paste_into(&mut clip, d.path(), STAMP);
        assert!(matches!(r, Err(FsError::TooLarge)));
        assert!(names(d.path()).is_empty());
    }

    #[test]
    fn mismatched_rgba_length_is_other() {
        let d = tempfile::tempdir().unwrap();
        let mut clip = image_clip(ClipImage {
            width: 2,
            height: 2,
            rgba: vec![0; 15],
        });
        let r = paste_into(&mut clip, d.path(), STAMP);
        assert!(matches!(r, Err(FsError::Other)));
        assert!(names(d.path()).is_empty());
    }

    #[test]
    fn unreadable_clipboard_image_is_other() {
        let d = tempfile::tempdir().unwrap();
        let mut clip = FakeClip {
            files: None,
            image: Err(Unreadable),
        };
        let r = paste_into(&mut clip, d.path(), STAMP);
        assert!(matches!(r, Err(FsError::Other)));
        assert!(names(d.path()).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn unwritable_directory_reports_the_reason() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("ro");
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
        let r = paste_into(&mut image_clip(rgba_2x2()), &dir, STAMP);
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(r, Err(FsError::Denied | FsError::ReadOnly)));
        assert!(names(&dir).is_empty());
    }

    /// 源目录：a.png、b.JPG、c.webp、notes.txt、一个文件夹。
    fn sources(src: &Path) -> Vec<PathBuf> {
        for n in ["a.png", "b.JPG", "c.webp", "notes.txt"] {
            fs::write(src.join(n), n.as_bytes()).unwrap();
        }
        fs::create_dir(src.join("folder.png")).unwrap();
        vec![
            src.join("a.png"),
            src.join("b.JPG"),
            src.join("c.webp"),
            src.join("notes.txt"),
            src.join("folder.png"),
            src.join("missing.png"),
        ]
    }

    #[test]
    fn files_are_filtered_and_counted() {
        let s = tempfile::tempdir().unwrap();
        let d = tempfile::tempdir().unwrap();
        let dest = d.path();
        let mut clip = files_clip(sources(s.path()));
        let out = paste_into(&mut clip, dest, STAMP).unwrap();
        assert_eq!(out.source, PasteSource::Files);
        assert_eq!(out.paths.len(), 3);
        assert_eq!(out.ignored, 3);
        assert!(out.failed.is_empty());
        assert!(dest.join("b.JPG").exists());
        assert_eq!(names(dest), vec!["a.png", "b.JPG", "c.webp"]);
        assert_eq!(
            out.steps,
            out.paths
                .iter()
                .map(|p| Step::Trash(p.clone()))
                .collect::<Vec<_>>()
        );
        assert_eq!(out.hints.len(), 3);
    }

    #[test]
    fn files_pasted_into_their_own_directory_get_numbered() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path();
        fs::write(dir.join("a.png"), b"a").unwrap();
        let first = paste_into(&mut files_clip(vec![dir.join("a.png")]), dir, STAMP).unwrap();
        assert_eq!(first.paths, vec![dir.join("a_2.png")]);
        let second = paste_into(&mut files_clip(vec![dir.join("a.png")]), dir, STAMP).unwrap();
        assert_eq!(second.paths, vec![dir.join("a_3.png")]);
    }

    #[test]
    fn only_non_images_is_none_with_ignored() {
        let s = tempfile::tempdir().unwrap();
        let d = tempfile::tempdir().unwrap();
        fs::write(s.path().join("notes.txt"), b"x").unwrap();
        fs::create_dir(s.path().join("folder")).unwrap();
        let mut clip = files_clip(vec![s.path().join("notes.txt"), s.path().join("folder")]);
        let out = paste_into(&mut clip, d.path(), STAMP).unwrap();
        assert_eq!(out.source, PasteSource::None);
        assert_eq!(out.ignored, 2);
        assert!(out.paths.is_empty() && out.steps.is_empty() && out.failed.is_empty());
        assert!(names(d.path()).is_empty());
    }

    #[test]
    fn empty_clipboard_is_none() {
        let d = tempfile::tempdir().unwrap();
        let mut clip = FakeClip {
            files: None,
            image: Ok(None),
        };
        let out = paste_into(&mut clip, d.path(), STAMP).unwrap();
        assert_eq!(out.source, PasteSource::None);
        assert_eq!(out.ignored, 0);
        assert!(out.paths.is_empty() && out.steps.is_empty() && out.hints.is_empty());
    }

    #[test]
    fn files_win_when_both_present() {
        let s = tempfile::tempdir().unwrap();
        let d = tempfile::tempdir().unwrap();
        fs::write(s.path().join("a.png"), b"a").unwrap();
        let mut clip = FakeClip {
            files: Some(vec![s.path().join("a.png")]),
            image: Ok(Some(rgba_2x2())),
        };
        let out = paste_into(&mut clip, d.path(), STAMP).unwrap();
        assert_eq!(out.source, PasteSource::Files);
        assert_eq!(names(d.path()), vec!["a.png"]);
    }

    #[test]
    fn missing_target_directory_is_not_found() {
        let d = tempfile::tempdir().unwrap();
        let gone = d.path().join("gone");
        // 位图：NotFound，且不会顺手把目录建出来。
        let r = paste_into(&mut image_clip(rgba_2x2()), &gone, STAMP);
        assert!(matches!(r, Err(FsError::NotFound)));
        assert!(!gone.exists());
        // 目标是文件而不是目录：同样 NotFound。
        let file = d.path().join("f.png");
        fs::write(&file, b"x").unwrap();
        let r = paste_into(&mut image_clip(rgba_2x2()), &file, STAMP);
        assert!(matches!(r, Err(FsError::NotFound)));
        // 文件：每项失败 NotFound，名字是源文件名。
        let s = tempfile::tempdir().unwrap();
        fs::write(s.path().join("a.png"), b"a").unwrap();
        fs::write(s.path().join("b.png"), b"b").unwrap();
        let mut clip = files_clip(vec![s.path().join("a.png"), s.path().join("b.png")]);
        let out = paste_into(&mut clip, &gone, STAMP).unwrap();
        assert!(out.paths.is_empty());
        assert!(out.steps.is_empty());
        let failed: Vec<(String, FsError)> =
            out.failed.into_iter().map(|f| (f.name, f.code)).collect();
        assert_eq!(
            failed,
            vec![
                ("a.png".to_string(), FsError::NotFound),
                ("b.png".to_string(), FsError::NotFound)
            ]
        );
        assert!(!gone.exists());
    }

    #[test]
    fn first_file_picks_the_first_path() {
        let folder = PathBuf::from("/some/folder");
        let mut clip = FakeClip {
            files: Some(vec![folder.clone(), PathBuf::from("/some/a.png")]),
            image: Ok(Some(rgba_2x2())),
        };
        assert!(matches!(
            first_file(&mut clip),
            (PasteOpen::Opened, Some(p)) if p == folder
        ));
        assert!(matches!(
            first_file(&mut image_clip(rgba_2x2())),
            (PasteOpen::Image, None)
        ));
        let mut empty = FakeClip {
            files: None,
            image: Ok(None),
        };
        assert!(matches!(first_file(&mut empty), (PasteOpen::None, None)));
        let mut unreadable = FakeClip {
            files: None,
            image: Err(Unreadable),
        };
        assert!(matches!(
            first_file(&mut unreadable),
            (PasteOpen::Image, None)
        ));
    }

    #[test]
    fn beside_resolves_to_the_parent_of_a_registered_file() {
        let registry = Registry::default();
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("sub").join("x.png");
        let id = registry.register(&file).0;
        assert_eq!(beside_dir(&registry, id), Ok(d.path().join("sub")));
        assert_eq!(beside_dir(&registry, id + 1000), Err(FsError::NotFound));
    }

    #[test]
    fn paste_target_deserializes() {
        let t: PasteTarget = serde_json::from_str(r#"{"kind":"dir","dir":""}"#).unwrap();
        assert!(matches!(t, PasteTarget::Dir { dir } if dir.is_empty()));
        let t: PasteTarget = serde_json::from_str(r#"{"kind":"beside","id":7}"#).unwrap();
        assert!(matches!(t, PasteTarget::Beside { id: 7 }));
        let t: PasteTarget = serde_json::from_str(r#"{"kind":"path","path":"/a"}"#).unwrap();
        assert!(matches!(t, PasteTarget::Path { path } if path == "/a"));
    }

    #[test]
    fn report_serializes_to_the_agreed_shape() {
        let r = PasteReport {
            source: PasteSource::Files,
            ids: vec![3, 4],
            ignored: 1,
            failed: vec![PasteFailure {
                name: "a.png".into(),
                code: FsError::Exists,
            }],
            token: Some(9),
            outside: false,
        };
        assert_eq!(
            serde_json::to_value(&r).unwrap(),
            serde_json::json!({
                "source": "files", "ids": [3, 4], "ignored": 1,
                "failed": [{"name": "a.png", "code": "exists"}],
                "token": 9, "outside": false
            })
        );
        assert_eq!(serde_json::to_value(PasteSource::None).unwrap(), "none");
        assert_eq!(serde_json::to_value(PasteOpen::Opened).unwrap(), "opened");
        assert_eq!(serde_json::to_value(PasteOpen::Image).unwrap(), "image");
    }
}
