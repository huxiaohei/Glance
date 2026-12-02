//! 建索引计时（release 跑才有意义）。要先生成样张：
//! `cargo run --release -p gen-fixtures -- photos --out fixtures/photos`
//! `cargo test --release -p glance --test index_build -- --ignored --nocapture`
//!
//! 没有 `fixtures/photos` 时测试失败（不是跳过）。
//! 用正式的 `Handle::start`（工作线程数与正式相同）对 `fixtures/photos` 建索引，空缩略图缓存，
//! 文件刚生成过、多半在系统文件缓存里（冷缓存不测）。打印每张平均耗时与外推到 1 万张的时间，
//! 另在单线程上逐段计时（元数据、特征、其中的缩小解码与主色）。

use glance_imaging::{RgbaView, dominant_colors, features, jpeg_small};
use glance_lib::catalog::registry::Registry;
use glance_lib::decode::Decoder;
use glance_lib::search::build::{run_features, run_meta};
use glance_lib::search::model::Stage;
use glance_lib::search::worker::{Handle, LibRoot};
use glance_lib::thumbs::ThumbCache;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// 外推到 1 万张的上限。
const BUDGET_10K: Duration = Duration::from_secs(180);
/// 单线程逐段计时取的张数。
const SAMPLE: usize = 20;

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn median(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[v.len() / 2]
}

#[test]
#[ignore]
fn index_build() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures/photos");
    // 没有样张不能算通过：明确失败，免得计时没跑也显示 ok。
    assert!(
        root.exists(),
        "{} 不存在：先运行 cargo run --release -p gen-fixtures -- photos --out fixtures/photos",
        root.display()
    );
    let root = root.canonicalize().unwrap();
    let mut files: Vec<PathBuf> = std::fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "jpg"))
        .collect();
    files.sort();
    let count = files.len() as u32;
    assert!(count > 0);

    // 单线程逐段计时（空缩略图缓存）。
    let tmp = tempfile::tempdir().unwrap();
    let thumbs = ThumbCache::new(tmp.path().join("thumbs-sample"));
    let (mut meta_t, mut feat_t, mut small_t, mut feats_t, mut colors_t) =
        (vec![], vec![], vec![], vec![], vec![]);
    for (n, f) in files.iter().take(SAMPLE).enumerate() {
        let t = Instant::now();
        let m = run_meta(f).unwrap();
        meta_t.push(t.elapsed());
        assert_eq!((m.rec.w, m.rec.h), (4000, 3000), "第 {n} 张尺寸");
        assert!(m.rec.shot_ms.is_some(), "第 {n} 张应有拍摄时间");
        let t = Instant::now();
        let out = run_features(f, &thumbs, Decoder::SYSTEM).unwrap();
        feat_t.push(t.elapsed());
        assert_eq!(out.stage, Stage::Featured, "第 {n} 张应建出特征");
        let bytes = std::fs::read(f).unwrap();
        let t = Instant::now();
        let small = jpeg_small(&bytes, 320).unwrap();
        small_t.push(t.elapsed());
        let view = || RgbaView {
            width: small.width,
            height: small.height,
            data: &small.rgba,
        };
        let t = Instant::now();
        let _ = features(view());
        feats_t.push(t.elapsed());
        let t = Instant::now();
        let _ = dominant_colors(view());
        colors_t.push(t.elapsed());
    }
    println!("单线程（{SAMPLE} 张的中位数）：");
    println!("  run_meta {:.1} ms", ms(median(meta_t)));
    println!("  run_features {:.1} ms", ms(median(feat_t)));
    println!("    其中 jpeg_small {:.1} ms", ms(median(small_t)));
    println!("    其中 features {:.1} ms", ms(median(feats_t)));
    println!("      其中 dominant_colors {:.1} ms", ms(median(colors_t)));

    // 端到端：正式的索引线程与工作线程。
    let registry = Arc::new(Registry::default());
    let index = Handle::start(
        tmp.path().join("cache"),
        registry,
        ThumbCache::new(tmp.path().join("thumbs")),
        Box::new(|_| {}),
    );
    let start = Instant::now();
    index.libraries(vec![LibRoot {
        id: 1,
        uid: "photos".into(),
        root: root.clone(),
        online: true,
    }]);
    let end = start + Duration::from_secs(30 * 60);
    loop {
        let s = index.status();
        if s.total == count && s.indexed == count {
            break;
        }
        assert!(
            Instant::now() < end,
            "30 分钟内没建完：{} / {}",
            s.indexed,
            s.total
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let took = start.elapsed();
    let unreadable = files
        .iter()
        .filter(|f| {
            index
                .rec_of((*f).clone())
                .is_none_or(|(_, r)| r.stage != Stage::Featured)
        })
        .count();
    let workers = std::thread::available_parallelism()
        .map_or(2, |n| n.get() / 2)
        .clamp(2, 4);
    let per = took / count;
    let ext = per * 10_000;
    println!(
        "端到端：{count} 张 {:.1} s（{workers} 条工作线程），每张平均 {:.1} ms，外推 1 万张 {:.1} s",
        took.as_secs_f64(),
        ms(per),
        ext.as_secs_f64()
    );
    assert_eq!(unreadable, 0, "有 {unreadable} 张没建出特征");
    assert!(
        ext <= BUDGET_10K,
        "外推 1 万张 {:.1} s，超过 180 s",
        ext.as_secs_f64()
    );
}
