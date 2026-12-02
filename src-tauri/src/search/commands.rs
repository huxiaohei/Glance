//! 搜索的前端命令（设计 9.1）。

use super::query::{Clock, SearchQuery};
use super::worker::{Handle, KnownFn, QueryReq};
use crate::catalog::session::Sessions;
use serde::{Deserialize, Serialize};
use tauri::Manager;

/// 前端的时钟：`tzOffsetMin` 是当地比 UTC 快的分钟数。
#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ClockArg {
    pub now_ms: i64,
    pub tz_offset_min: i32,
}

impl From<ClockArg> for Clock {
    fn from(c: ClockArg) -> Clock {
        Clock {
            now_ms: c.now_ms,
            tz_offset_min: c.tz_offset_min,
        }
    }
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScoredId {
    pub id: u32,
    pub score: u32,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SearchQueryResult {
    /// 已按相关度排好。
    pub items: Vec<ScoredId>,
    pub pending: u32,
    pub offline: u32,
}

/// 在当前目录会话的根涉及的索引里求值，只返回当前会话里的 `FileId`；
/// `generation` 不是当前会话时返回空结果。
#[tauri::command]
pub async fn search_query(
    query: SearchQuery,
    clock: ClockArg,
    generation: u32,
    app: tauri::AppHandle,
) -> SearchQueryResult {
    tauri::async_runtime::spawn_blocking(move || {
        run_query(
            &app.state::<Sessions>(),
            &app.state::<Handle>(),
            query,
            clock.into(),
            generation,
        )
    })
    .await
    .unwrap_or_default()
}

/// [`search_query`] 的主体（不依赖 Tauri）。
pub(crate) fn run_query(
    sessions: &Sessions,
    index: &Handle,
    query: SearchQuery,
    clock: Clock,
    generation: u32,
) -> SearchQueryResult {
    // 相似的参照图要由之后的命令取特征：这里还接不上，宁可不给结果也不给不相干的结果。
    if query.similar.is_some() {
        return SearchQueryResult::default();
    }
    let Some((root, recursive, version)) = sessions.known_head(generation) else {
        return SearchQueryResult::default();
    };
    // 快照只在索引线程要核对时才复制（版本变了、根不在素材库里）。
    let sink = sessions.known_sink();
    let known: KnownFn = Box::new(move || {
        sink.lock()
            .unwrap_or_else(|e| e.into_inner())
            .items_of(generation)
    });
    let scope = index.folder_scope(generation, root, recursive, version, known);
    let resp = index.query(QueryReq {
        query,
        clock,
        scope,
        similar: None,
    });
    // 只留当前会话里的文件；求值期间换了会话，这份结果已没人要。
    let Some(hits) = sessions.known_retain(generation, resp.hits) else {
        return SearchQueryResult::default();
    };
    SearchQueryResult {
        items: hits
            .into_iter()
            .map(|(id, score)| ScoredId { id: id.0, score })
            .collect(),
        pending: resp.pending,
        offline: resp.offline,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::registry::Registry;
    use crate::catalog::session::{self, resolve_open_target};
    use crate::decode::Decoder;
    use crate::search::build::{run_features, run_meta};
    use crate::search::worker::{LibRoot, Runner};
    use crate::thumbs::ThumbCache;
    use glance_imaging::testkit::color_blocks;
    use serde_json::json;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;

    struct World {
        _dir: tempfile::TempDir,
        base: PathBuf,
        registry: Arc<Registry>,
        sessions: Sessions,
        index: Handle,
        seq: std::cell::Cell<u64>,
    }

    impl World {
        fn new() -> World {
            let dir = tempfile::tempdir().unwrap();
            let base = std::fs::canonicalize(dir.path()).unwrap();
            let registry = Arc::new(Registry::default());
            let thumbs = ThumbCache::new(base.join("cache").join("thumbs"));
            let runner = Runner {
                meta: Box::new(run_meta),
                features: Box::new(move |p| run_features(p, &thumbs, Decoder::SYSTEM)),
                gate: Decoder::SYSTEM.gate,
            };
            let index = Handle::start_with(
                base.join("cache"),
                registry.clone(),
                runner,
                2,
                Duration::from_secs(5),
                Box::new(|_| {}),
            );
            let sessions = Sessions::default();
            sessions.set_index(index.clone());
            World {
                _dir: dir,
                base,
                registry,
                sessions,
                index,
                seq: std::cell::Cell::new(0),
            }
        }

        fn put(&self, rel: &str) {
            let p = self.base.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, color_blocks(16, 16, &[([200, 10, 10, 255], 1.0)])).unwrap();
        }

        /// 像 `open_path` 那样打开一个目录：扫描、登记，事件写进会话快照。
        fn open(&self, rel: &str, recursive: bool) -> u32 {
            self.seq.set(self.seq.get() + 1);
            let (g, _) = self.sessions.begin(self.seq.get()).unwrap();
            let target = resolve_open_target(&self.base.join(rel), recursive).unwrap();
            let (tx, _rx) = std::sync::mpsc::channel();
            self.sessions
                .attach_scoped(g, target.root.clone(), recursive, tx);
            let sink = self.sessions.known_sink();
            session::run(g, &target, &self.registry, &AtomicBool::new(false), &|e| {
                sink.lock().unwrap().apply(&e)
            });
            g
        }

        fn query(&self, generation: u32, q: serde_json::Value) -> SearchQueryResult {
            let mut v = json!({"text": "", "scope": {"kind": "folder"}});
            v.as_object_mut()
                .unwrap()
                .extend(q.as_object().unwrap().clone());
            run_query(
                &self.sessions,
                &self.index,
                serde_json::from_value(v).unwrap(),
                Clock {
                    now_ms: 0,
                    tz_offset_min: 0,
                },
                generation,
            )
        }

        fn names(&self, r: &SearchQueryResult) -> Vec<String> {
            let mut v: Vec<String> = r
                .items
                .iter()
                .map(|s| {
                    let p = self.registry.path(crate::catalog::registry::FileId(s.id));
                    rel(&self.base, &p.unwrap())
                })
                .collect();
            v.sort();
            v
        }
    }

    fn rel(base: &Path, p: &Path) -> String {
        p.strip_prefix(base)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/")
    }

    #[test]
    fn search_query_root_inside_a_library_returns_only_that_subfolder() {
        let w = World::new();
        for f in [
            "lib/top.png",
            "lib/sub/one.png",
            "lib/sub/deep/two.png",
            "lib/other/three.png",
        ] {
            w.put(f);
        }
        w.index.libraries(vec![LibRoot {
            uid: "L1".into(),
            root: w.base.join("lib"),
            online: true,
        }]);
        let end = std::time::Instant::now() + Duration::from_secs(20);
        while w.index.status().total < 4 {
            assert!(std::time::Instant::now() < end, "素材库没列出来");
            std::thread::sleep(Duration::from_millis(10));
        }
        let g = w.open("lib/sub", true);
        let r = w.query(g, json!({"text": "png"}));
        assert_eq!(w.names(&r), ["lib/sub/deep/two.png", "lib/sub/one.png"]);
        assert_eq!(r.offline, 0);
        // 不含子目录：只要根的直接下级。
        let g = w.open("lib/sub", false);
        let r = w.query(g, json!({"text": "png"}));
        assert_eq!(w.names(&r), ["lib/sub/one.png"]);
    }

    #[test]
    fn search_query_in_a_plain_folder_finds_names_at_once() {
        let w = World::new();
        w.put("plain/cat.png");
        w.put("plain/dog.png");
        let g = w.open("plain", true);
        let r = w.query(g, json!({"text": "cat"}));
        assert_eq!(w.names(&r), ["plain/cat.png"]);
    }

    #[test]
    fn search_query_with_a_stale_generation_is_empty() {
        let w = World::new();
        w.put("plain/cat.png");
        let old = w.open("plain", true);
        let r = w.query(old, json!({"text": "cat"}));
        assert_eq!(r.items.len(), 1);
        let new = w.open("plain", true);
        assert_ne!(old, new);
        assert_eq!(
            w.query(old, json!({"text": "cat"})),
            SearchQueryResult::default()
        );
        assert_eq!(w.query(new, json!({"text": "cat"})).items.len(), 1);
    }

    #[test]
    fn search_query_result_serializes_in_camel_case() {
        let r = SearchQueryResult {
            items: vec![ScoredId { id: 3, score: 9 }],
            pending: 1,
            offline: 2,
        };
        assert_eq!(
            serde_json::to_string(&r).unwrap(),
            r#"{"items":[{"id":3,"score":9}],"pending":1,"offline":2}"#
        );
        let c: ClockArg = serde_json::from_str(r#"{"nowMs":5,"tzOffsetMin":480}"#).unwrap();
        assert_eq!((c.now_ms, c.tz_offset_min), (5, 480));
    }

    /// 5 万条已知条目、快照不变时反复查文件名：取中位数，目标 ≤ 200 ms。
    /// `cargo test --release -p glance search_query_timing_50k -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn search_query_timing_50k() {
        use crate::catalog::events::{CatalogEvent, Entry};
        use crate::search::build::{Gone, MetaOut};
        use crate::search::model::{Rec, Stage};
        let dir = tempfile::tempdir().unwrap();
        let base = std::fs::canonicalize(dir.path()).unwrap();
        let root = base.join("plain");
        std::fs::create_dir_all(&root).unwrap();
        let registry = Arc::new(Registry::default());
        // 不碰磁盘：元数据一律“读不出”（大小、修改时间与条目一致），不派特征任务。
        let runner = Runner {
            meta: Box::new(|_| {
                let mut rec = Rec::listed("", 1, 1);
                rec.stage = Stage::Unreadable;
                Ok(MetaOut {
                    rec,
                    prompt: None,
                    camera: None,
                })
            }),
            features: Box::new(|_| Err(Gone)),
            gate: Decoder::SYSTEM.gate,
        };
        let index = Handle::start_with(
            base.join("cache"),
            registry.clone(),
            runner,
            2,
            Duration::from_secs(5),
            Box::new(|_| {}),
        );
        let sessions = Sessions::default();
        sessions.note(1);
        let (g, _) = sessions.begin(1).unwrap();
        let (tx, _rx) = std::sync::mpsc::channel();
        sessions.attach_scoped(g, root.clone(), true, tx);
        let entries: Vec<Entry> = (0..50_000u32)
            .map(|i| {
                let rel = format!("第{}组/图片_{:05}.png", i / 500, i);
                let id = registry.register(&root.join(&rel)).0;
                Entry {
                    id,
                    rel_path: rel,
                    size: 1,
                    mtime_ms: 1,
                }
            })
            .collect();
        sessions
            .known_sink()
            .lock()
            .unwrap()
            .apply(&CatalogEvent::Batch {
                generation: g,
                entries,
            });
        let q = || {
            serde_json::from_value::<SearchQuery>(
                json!({"text": "图片_1234", "scope": {"kind": "folder"}}),
            )
            .unwrap()
        };
        let clock = Clock {
            now_ms: 0,
            tz_offset_min: 0,
        };
        let t0 = std::time::Instant::now();
        let first = run_query(&sessions, &index, q(), clock, g);
        let first_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert!(!first.items.is_empty());
        let mut runs = Vec::new();
        for _ in 0..15 {
            let t0 = std::time::Instant::now();
            let r = run_query(&sessions, &index, q(), clock, g);
            runs.push(t0.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(r.items.len(), first.items.len());
        }
        runs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let median = runs[runs.len() / 2];
        println!(
            "search_query_timing_50k: 首次（含核对）{first_ms:.1} ms；之后中位数 {median:.1} ms {runs:?}"
        );
        assert!(median <= 200.0, "中位数 {median:.1} ms");
    }
}
