//! 标注跟着文件走：真实临时目录、真实工作线程与真实的文件操作函数。
//! `overwrite_undo_keeps_annotation` 会把测试自己写出的文件放进系统废纸篓，只在显式指定 `--ignored` 时运行。

use glance_lib::catalog::registry::{FileId, Registry};
use glance_lib::catalog::session::Sessions;
use glance_lib::edit::EditState;
use glance_lib::edit::commands::{SaveMode, run_save};
use glance_lib::fileops::commands::{
    Ctx, Dest, RecentTargets, run_rename, run_rename_dir, run_transfer, run_trash_dir, run_undo,
};
use glance_lib::fileops::ops::Conflict;
use glance_lib::fileops::undo::{OpKind, UndoLog};
use glance_lib::library::model::Items;
use glance_lib::library::{AddPath, EditOp, Handle, LibraryEvent, store};
use glance_lib::state::session::SessionStore;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SEC2: Duration = Duration::from_secs(2);

struct World {
    _dir: tempfile::TempDir,
    lib: PathBuf,
    registry: Arc<Registry>,
    sessions: Sessions,
    undo: UndoLog,
    recents: RecentTargets,
    library: Handle,
    events: Arc<Mutex<Vec<LibraryEvent>>>,
}

impl World {
    fn new() -> Self {
        Self::in_dir(tempfile::tempdir().unwrap())
    }

    fn in_dir(dir: tempfile::TempDir) -> Self {
        let base = fs::canonicalize(dir.path()).unwrap();
        let lib = base.join("lib");
        fs::create_dir_all(&lib).unwrap();
        fs::create_dir_all(base.join("home")).unwrap();
        let registry = Arc::new(Registry::default());
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        let undo = UndoLog::default();
        let library = Handle::start(
            base.join("config"),
            base.join("home"),
            vec![base.join("config")],
            registry.clone(),
            true,
            Box::new(move |ev| sink.lock().unwrap().push(ev)),
            undo.clone(),
            Arc::new(SessionStore::memory()),
            0,
            None,
        );
        library.add(AddPath::Abs(lib.clone())).unwrap();
        World {
            _dir: dir,
            lib,
            registry,
            sessions: Sessions::default(),
            undo,
            recents: RecentTargets::memory(),
            library,
            events,
        }
    }

    fn img(&self, rel: &str, bytes: &[u8]) -> FileId {
        let p = self.lib.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, bytes).unwrap();
        self.registry.register(&p)
    }

    fn tag(&self, id: FileId, tag: &str) {
        let r = self.library.edit(
            vec![id],
            EditOp::Tags {
                add: vec![tag.into()],
                remove: vec![],
            },
        );
        assert_eq!(r.done, 1);
    }

    fn tags_at(&self, rel: &str) -> Vec<String> {
        let id = self.registry.register(&self.lib.join(rel));
        self.library.get(id).map(|a| a.tags).unwrap_or_default()
    }

    fn items(&self) -> Items {
        self.library.flush(SEC2);
        let bytes = fs::read(self.lib.join(".glance").join(store::FILE)).unwrap();
        store::parse(&bytes).unwrap().items
    }

    fn ctx(&self) -> Ctx<'_> {
        Ctx {
            registry: &self.registry,
            sessions: &self.sessions,
            undo: &self.undo,
            recents: &self.recents,
            library: &self.library,
        }
    }
}

fn to_path(p: &Path) -> Dest {
    Dest::Path {
        path: p.to_string_lossy().into_owned(),
    }
}

#[test]
fn rename_move_copy_keep_annotations() {
    let w = World::new();
    let a = w.img("a.png", b"aaa");
    w.tag(a, "角色");

    let r = run_rename(&w.registry, &w.sessions, &w.undo, &w.library, a.0, "b.png");
    assert_eq!(r.done.len(), 1);
    let b = w.registry.register(&w.lib.join("b.png"));

    let sub = w.lib.join("sub");
    fs::create_dir_all(&sub).unwrap();
    let r = run_transfer(
        &w.ctx(),
        OpKind::Move,
        &[b.0],
        &to_path(&sub),
        Conflict::Skip,
        None,
    );
    assert_eq!(r.done.len(), 1);
    let moved = w.registry.register(&sub.join("b.png"));

    let r = run_transfer(
        &w.ctx(),
        OpKind::Copy,
        &[moved.0],
        &to_path(&w.lib),
        Conflict::Skip,
        None,
    );
    assert_eq!(r.done.len(), 1);

    let items = w.items();
    // 改名、移动：旧键留清除记录，新键带标注。
    assert!(items["a.png"].is_clear());
    assert_eq!(items["sub/b.png"].tags, vec!["角色"]);
    // 复制：新键得到一份完整拷贝（它原来的清除记录被覆盖）。
    assert_eq!(items["b.png"].tags, vec!["角色"]);
    assert!(items["b.png"].is_live());
    assert_eq!(w.tags_at("sub/b.png"), vec!["角色"]);
    assert_eq!(w.tags_at("b.png"), vec!["角色"]);
}

#[test]
fn rename_and_trash_dir_keep_annotations() {
    let w = World::new();
    let a = w.img("d/a.png", b"aaa");
    w.tag(a, "x");
    let root = w.lib.clone();
    let (tx, _rx) = std::sync::mpsc::channel();
    w.sessions.note(1);
    let (generation, _) = w.sessions.begin(1).unwrap();
    w.sessions.attach_scoped(generation, root, true, tx);

    let ok = run_rename_dir(&w.sessions, &w.undo, &w.library, "d", "n").unwrap();
    assert_eq!(ok.dir, "n");
    let items = w.items();
    assert_eq!(items["n/a.png"].tags, vec!["x"]);
    assert_eq!(w.tags_at("n/a.png"), vec!["x"]);

    run_undo(&w.sessions, &w.undo, &w.library);
    let items = w.items();
    assert_eq!(items["d/a.png"].tags, vec!["x"]);
    assert_eq!(w.tags_at("d/a.png"), vec!["x"]);

    // 删除（进废纸篓）文件夹：不在 --ignored 里跑真实废纸篓，这里只验素材库根被拒。
    assert!(run_trash_dir(&w.sessions, &w.undo, &w.library, "", false).is_err());
}

#[test]
fn external_rename_is_recovered_on_open() {
    let w = World::new();
    let a = w.img("a.png", b"some image bytes");
    w.tag(a, "x");
    w.library.flush(SEC2); // 补出指纹
    fs::rename(w.lib.join("a.png"), w.lib.join("c.png")).unwrap();
    let c = w.registry.register(&w.lib.join("c.png"));
    w.library
        .session_opened(1, w.lib.clone(), true, vec![(c.0, w.lib.join("c.png"))]);
    let items = w.items();
    assert_eq!(items["c.png"].tags, vec!["x"]);
    assert!(!items["a.png"].is_live());
    assert_eq!(w.tags_at("c.png"), vec!["x"]);
    assert!(w.events.lock().unwrap().iter().any(|e| matches!(
        e,
        LibraryEvent::Annots { generation: 1, items } if items.iter().any(|i| i.id == c.0)
    )));
}

#[test]
#[ignore]
fn overwrite_undo_keeps_annotation() {
    use glance_imaging::{EditParams, PngMode, RgbaView, encode_png_lossless};
    // 废纸篓要求文件与用户目录在同一卷上：临时目录建在用户目录下。
    let home = dirs::home_dir().expect("home dir");
    let dir = tempfile::Builder::new()
        .prefix(".glance-test-lib-")
        .tempdir_in(home)
        .unwrap();
    let w = World::in_dir(dir);
    let (wd, ht) = (64u32, 48u32);
    let data: Vec<u8> = (0..wd * ht)
        .flat_map(|i| [(i % wd) as u8, (i / wd) as u8, 90, 255])
        .collect();
    let png = encode_png_lossless(
        RgbaView {
            width: wd,
            height: ht,
            data: &data,
        },
        None,
    )
    .unwrap();
    let id = w.img("hero.png", &png);
    w.tag(id, "主图");
    w.library.flush(SEC2);

    let edit = EditState::default();
    let session = edit.open(&w.registry, id).unwrap().session;
    let params = EditParams::Compress {
        quality: 80,
        max_edge: None,
        png_mode: PngMode::Lossy,
    };
    let report = run_save(
        &edit,
        &w.registry,
        &w.sessions,
        &w.undo,
        &w.library,
        session,
        &params,
        &SaveMode::Overwrite,
    )
    .unwrap();
    assert!(report.token.is_some());
    assert_eq!(w.tags_at("hero.png"), vec!["主图"]);

    let undone = run_undo(&w.sessions, &w.undo, &w.library);
    assert!(undone.failed.is_empty(), "{:?}", undone.failed);
    assert_eq!(fs::read(w.lib.join("hero.png")).unwrap(), png);
    let items = w.items();
    assert!(items["hero.png"].is_live());
    assert_eq!(items["hero.png"].tags, vec!["主图"]);
    assert_eq!(w.tags_at("hero.png"), vec!["主图"]);
}

#[test]
#[ignore]
fn trash_dir_undo_keeps_annotation_without_fingerprint() {
    // 废纸篓要求文件与用户目录在同一卷上：临时目录建在用户目录下；只动测试自己的文件。
    let home = dirs::home_dir().expect("home dir");
    let dir = tempfile::Builder::new()
        .prefix(".glance-test-lib-")
        .tempdir_in(home)
        .unwrap();
    let w = World::in_dir(dir);
    let a = w.img("d/a.png", b"aaa");
    w.tag(a, "x");
    let (tx, _rx) = std::sync::mpsc::channel();
    w.sessions.note(1);
    let (generation, _) = w.sessions.begin(1).unwrap();
    w.sessions
        .attach_scoped(generation, w.lib.clone(), true, tx);

    // 打标签后立刻删除：工作线程还没来得及补指纹。
    run_trash_dir(&w.sessions, &w.undo, &w.library, "d", false).unwrap();
    assert!(!w.lib.join("d").exists());
    let items = w.items();
    assert!(!items["d/a.png"].is_live());

    let undone = run_undo(&w.sessions, &w.undo, &w.library);
    assert!(undone.failed.is_empty(), "{:?}", undone.failed);
    assert!(w.lib.join("d/a.png").is_file());
    let items = w.items();
    assert!(items["d/a.png"].is_live(), "{:?}", items.get("d/a.png"));
    assert_eq!(w.tags_at("d/a.png"), vec!["x"]);
}
