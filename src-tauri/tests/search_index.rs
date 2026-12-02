//! 搜索索引的端到端测试：真实索引线程、真实临时素材库。
//! 非 ignore 的用例经 `Handle::hints` 投递路径提示（不起监听，不依赖真实文件事件）；
//! `search_watch_live` 依赖系统的文件事件，只在 `--ignored` 时运行：
//! `cargo test -p glance --test search_index -- --ignored`

use glance_imaging::{RgbaView, encode_png_lossless};
use glance_lib::catalog::reconcile::FsHint;
use glance_lib::catalog::registry::Registry;
use glance_lib::search::events::SearchEvent;
use glance_lib::search::query::{Clock, SearchQuery};
use glance_lib::search::watch::WatchMode;
use glance_lib::search::worker::{Handle, LibRoot, QueryReq};
use glance_lib::thumbs::ThumbCache;
use serde_json::json;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn png(shade: u8) -> Vec<u8> {
    let data = vec![shade; 4 * 8 * 8];
    encode_png_lossless(
        RgbaView {
            width: 8,
            height: 8,
            data: &data,
        },
        None,
    )
    .unwrap()
}

struct World {
    _dir: tempfile::TempDir,
    lib: PathBuf,
    registry: Arc<Registry>,
    index: Handle,
    events: Arc<Mutex<Vec<SearchEvent>>>,
}

impl World {
    fn new(watch: WatchMode) -> World {
        let dir = tempfile::tempdir().unwrap();
        // 先取规范路径：监听事件给的是规范路径（macOS 的 /var 实为 /private/var）。
        let base = dir.path().canonicalize().unwrap();
        let lib = base.join("lib");
        fs::create_dir_all(&lib).unwrap();
        let registry = Arc::new(Registry::default());
        let events: Arc<Mutex<Vec<SearchEvent>>> = Arc::default();
        let ev = events.clone();
        let index = Handle::start_with_watch(
            base.join("cache"),
            registry.clone(),
            ThumbCache::new(base.join("cache").join("thumbs")),
            watch,
            Box::new(move |e| ev.lock().unwrap().push(e)),
        );
        World {
            _dir: dir,
            lib,
            registry,
            index,
            events,
        }
    }

    fn put(&self, rel: &str, shade: u8) {
        let p = self.lib.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, png(shade)).unwrap();
    }

    fn open(&self) {
        self.index.libraries(vec![LibRoot {
            id: 1,
            uid: "L1".into(),
            root: self.lib.clone(),
            online: true,
        }]);
    }

    fn found(&self, text: &str) -> Vec<String> {
        let q = json!({"text": text, "scope": {"kind": "all"}});
        let r = self.index.query(QueryReq {
            query: serde_json::from_value::<SearchQuery>(q).unwrap(),
            clock: Clock {
                now_ms: 0,
                tz_offset_min: 0,
            },
            scope: self.index.libs_scope(None),
            similar: None,
        });
        let mut v: Vec<String> = r
            .hits
            .iter()
            .map(|(id, _)| {
                let p = self.registry.path(*id).unwrap();
                p.strip_prefix(&self.lib)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        v.sort();
        v
    }

    /// 等到全部建完（done == total > 0 的进度出现过之后，状态里 indexed == total）。
    fn settle(&self, total: u32) {
        wait("建完", || {
            let s = self.index.status();
            s.total == total && s.indexed == total
        });
    }
}

fn wait(what: &str, mut ok: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !ok() {
        assert!(Instant::now() < end, "等不到：{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn at(w: &World, rel: &str) -> PathBuf {
    w.lib.join(rel)
}

#[test]
fn renamed_hint_moves_the_record_and_deleted_hint_drops_it() {
    let w = World::new(WatchMode::Off);
    w.put("red_cat.png", 200);
    w.put("sub/blue_dog.png", 50);
    w.open();
    w.settle(2);
    assert_eq!(w.found("cat"), vec!["red_cat.png"]);

    fs::rename(at(&w, "red_cat.png"), at(&w, "red_lion.png")).unwrap();
    w.index.hints(vec![FsHint::Renamed {
        from: at(&w, "red_cat.png"),
        to: at(&w, "red_lion.png"),
    }]);
    assert!(w.found("cat").is_empty());
    assert_eq!(w.found("lion"), vec!["red_lion.png"]);
    w.settle(2);

    fs::remove_file(at(&w, "sub/blue_dog.png")).unwrap();
    w.index
        .hints(vec![FsHint::Touched(at(&w, "sub/blue_dog.png"))]);
    assert!(w.found("dog").is_empty());
    w.settle(1);
    wait("Changed 事件", || {
        w.events
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, SearchEvent::Changed { .. }))
    });
}

#[test]
fn touched_hint_indexes_a_new_file() {
    let w = World::new(WatchMode::Off);
    w.put("a.png", 10);
    w.open();
    w.settle(1);
    w.put("fresh_apple.png", 90);
    w.index
        .hints(vec![FsHint::Touched(at(&w, "fresh_apple.png"))]);
    w.settle(2);
    assert_eq!(w.found("apple"), vec!["fresh_apple.png"]);
}

/// 真实文件事件：拷入一张，3 秒内可查到。
#[test]
#[ignore]
fn search_watch_live() {
    let w = World::new(WatchMode::Real);
    w.put("a.png", 10);
    w.open();
    w.settle(1);
    // 给监听器一点启动时间（它在另一条线程里起，起好后还会整棵核对一次）。
    std::thread::sleep(Duration::from_millis(500));
    w.put("live_pear.png", 120);
    let end = Instant::now() + Duration::from_secs(3);
    while w.found("pear").is_empty() {
        assert!(Instant::now() < end, "3 秒内没有查到新拷入的图");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(w.index.status().unwatched, 0);
}
