//! 拍摄时间读取验收。需要先用 gen-fixtures 生成样张：
//! `shots_10k` 用 `fixtures/shots10k`（`shots --count 10000`），
//! `shots_small_end_to_end` 用 `fixtures/shots`（`shots`，不带 `--count`）。
//! 只在显式指定 `--ignored` 时运行。

use glance_lib::catalog::events::CatalogEvent;
use glance_lib::catalog::registry::Registry;
use glance_lib::catalog::session::{run, OpenTarget};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;
use std::time::Instant;

type DimInfo = (Option<u32>, Option<u32>, Option<i64>);

#[derive(Default)]
struct Stats {
    done_ms: Option<u128>,
    finished_ms: Option<u128>,
    finished_count: usize,
    entries: usize,
    shots: usize,
    done_total: Option<usize>,
    paths: HashMap<u32, String>,
    dims: HashMap<u32, DimInfo>,
}

fn run_dir(root: PathBuf) -> Stats {
    let target = OpenTarget {
        root,
        recursive: true,
        focus_file: None,
    };
    let registry = Registry::default();
    let cancel = AtomicBool::new(false);
    let stats = Mutex::new(Stats::default());
    let start = Instant::now();

    run(1, &target, &registry, &cancel, &|event| {
        let ms = start.elapsed().as_millis();
        let mut s = stats.lock().unwrap();
        match event {
            CatalogEvent::Batch { entries, .. } => {
                s.entries += entries.len();
                for e in entries {
                    s.paths.insert(e.id, e.rel_path);
                }
            }
            CatalogEvent::Done { total, .. } => {
                s.done_ms = Some(ms);
                s.done_total = Some(total);
            }
            CatalogEvent::Dims { items, .. } => {
                for d in items {
                    if d.shot.is_some() {
                        s.shots += 1;
                    }
                    s.dims.insert(d.id, (d.w, d.h, d.shot));
                }
            }
            CatalogEvent::MetaProgress { finished, .. } => {
                if finished {
                    s.finished_count += 1;
                    s.finished_ms = Some(ms);
                }
            }
            other => panic!("打开流程不应发出 {other:?}"),
        }
    });
    stats.into_inner().unwrap()
}

#[test]
#[ignore]
fn shots_10k() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures/shots10k");
    if !root.exists() {
        println!(
            "跳过：{} 不存在，先运行 gen-fixtures shots --out fixtures/shots10k --count 10000",
            root.display()
        );
        return;
    }
    let s = run_dir(root);
    let done = s.done_ms.unwrap_or(0);
    let finished = s.finished_ms.unwrap_or(0);
    println!("Done: {done} ms");
    println!("最后一条 MetaProgress: {finished} ms");
    println!("从 Done 到 finished: {} ms", finished - done);
    println!("收到条目 {} 个，带拍摄时间 {} 个", s.entries, s.shots);

    assert_eq!(s.finished_count, 1, "finished 应恰一条");
    assert_eq!(s.done_total, Some(s.entries));
    assert_eq!(s.shots, s.entries, "每个文件都该读到拍摄时间");
}

#[test]
#[ignore]
fn shots_small_end_to_end() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures/shots");
    if !root.exists() {
        println!(
            "跳过：{} 不存在，先运行 gen-fixtures shots --out fixtures/shots",
            root.display()
        );
        return;
    }
    let s = run_dir(root);
    assert_eq!(s.finished_count, 1);
    assert_eq!(s.entries, 21);
    let by_name = |name: &str| -> DimInfo {
        let id = s
            .paths
            .iter()
            .find(|(_, p)| p.rsplit('/').next() == Some(name))
            .unwrap_or_else(|| panic!("找不到 {name}"))
            .0;
        s.dims[id]
    };
    // 没有拍摄时间的：有尺寸，shot 为 None
    for name in [
        "全零日期.jpg",
        "EXIF截断.jpg",
        "无EXIF-1.png",
        "无EXIF-2.png",
        "无EXIF-3.png",
    ] {
        let (w, h, shot) = by_name(name);
        assert!(w.is_some() && h.is_some(), "{name} 应有尺寸");
        assert_eq!(shot, None, "{name} 不该有拍摄时间");
    }
    // 其余 JPG 都有拍摄时间（含只有 DateTime 的那张）
    let without: Vec<_> = s
        .paths
        .iter()
        .filter(|(id, p)| p.ends_with(".jpg") && s.dims[id].2.is_none())
        .map(|(_, p)| p.clone())
        .collect();
    assert_eq!(
        without.len(),
        2,
        "没有拍摄时间的 JPG 应只有两张：{without:?}"
    );
    // 跨午夜四张按文件里的时间严格递增：甲 < 乙 < 丙 < 丁
    let t: Vec<i64> = ["午夜-甲.jpg", "午夜-乙.jpg", "午夜-丙.jpg", "午夜-丁.jpg"]
        .iter()
        .map(|n| by_name(n).2.expect("午夜样张应有拍摄时间"))
        .collect();
    assert!(t.windows(2).all(|w| w[0] < w[1]), "{t:?}");
    println!("跨午夜四张 shot: {t:?}");
    let first = by_name("同秒-先.jpg").2.expect("同秒-先 应有拍摄时间");
    let second = by_name("同秒-后.jpg").2.expect("同秒-后 应有拍摄时间");
    println!("同秒两张: 先 {first} 后 {second}");
    assert!(first < second, "同秒两张应先小后大：{first} {second}");
    assert_eq!(second - first, 800, "亚秒 10 与 90 应相差 800 毫秒");
}
