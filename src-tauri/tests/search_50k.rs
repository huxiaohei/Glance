//! 5 万张的查询与索引大小计时（release 跑才有意义）：
//! `cargo test --release -p glance --test search_50k -- --ignored --nocapture`
//!
//! 内存里造一个 5 万条记录的素材库索引（随机标签 0–5 个、备注、主色、指纹，文件名中英文混合），
//! 走与索引线程查询相同的一段：`compile_with` → `eval_index` → `rank` → 按库根拼路径登记 `FileId`。
//! 各查询跑 9 次取中位数。

use glance_imaging as gi;
use glance_lib::catalog::registry::Registry;
use glance_lib::search::mirror::AnnotLite;
use glance_lib::search::model::{Fmt, Index, Rec, RootKind, Stage};
use glance_lib::search::query::{
    Clock, SIMILAR_LIMIT, SearchQuery, SimilarTarget, compile_with, eval_index, rank,
};
use glance_lib::search::store;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const N: usize = 50_000;
const RUNS: usize = 9;
/// 相似指纹按簇生成：每簇 500 张彼此相近，簇与簇之间随机。
const CLUSTERS: usize = 100;

/// splitmix64，免得为测试引入随机数库。
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn pick<'a>(&mut self, xs: &[&'a str]) -> &'a str {
        xs[self.below(xs.len())]
    }

    /// 翻转 0..=max 个随机位。
    fn flip(&mut self, mut h: u64, max: usize) -> u64 {
        for _ in 0..self.below(max + 1) {
            h ^= 1 << self.below(64);
        }
        h
    }
}

const EN: [&str; 16] = [
    "cat", "dog", "sunset", "beach", "mountain", "city", "portrait", "food", "flower", "car",
    "night", "snow", "forest", "river", "bird", "street",
];
const ZH: [&str; 16] = [
    "猫", "狗", "日落", "海滩", "山峰", "城市", "人像", "美食", "花朵", "汽车", "夜景", "雪地",
    "森林", "河流", "飞鸟", "街道",
];
const DIRS: [&str; 8] = [
    "2024/旅行/京都",
    "2025/工作/设计稿",
    "素材/角色设计",
    "素材/背景",
    "screenshots",
    "inbox",
    "photos/2023/summer",
    "参考/赛博朋克",
];
const TAGS: [&str; 20] = [
    "风景",
    "人物",
    "参考",
    "配色",
    "UI",
    "图标",
    "风格/赛博朋克",
    "风格/水彩",
    "风格/像素",
    "项目/星火",
    "项目/白鲸",
    "待整理",
    "精选",
    "动物/猫",
    "动物/狗",
    "食物",
    "建筑",
    "夜景",
    "sunset",
    "moodboard",
];
const NOTES: [&str; 6] = [
    "客户喜欢这一张的配色，下次提案用",
    "reference for the night city scene",
    "来自小红书的灵感图",
    "background candidate, too busy?",
    "和设计稿第三版对比用",
    "print at A3",
];

fn lab_of(rng: &mut Rng) -> [u8; 3] {
    let rgb = [rng.next() as u8, rng.next() as u8, rng.next() as u8];
    gi::pack_lab(gi::srgb_to_oklab(rgb))
}

/// 造索引：返回索引与每簇的基准指纹（供相似查询取参照）。
fn build(root: &Path) -> Index {
    let mut rng = Rng(0x00C0_FFEE);
    let bases: Vec<(u64, u64)> = (0..CLUSTERS).map(|_| (rng.next(), rng.next())).collect();
    let mut ix = Index::new(
        root.to_path_buf(),
        RootKind::Lib {
            uid: "bench".into(),
        },
    );
    ix.cameras = vec![
        "Canon EOS R5".into(),
        "iPhone 15 Pro".into(),
        "X100V".into(),
    ];
    for i in 0..N {
        let dir = rng.pick(&DIRS);
        let name = match i % 3 {
            0 => format!("{}_{}_{i:05}.jpg", rng.pick(&ZH), rng.pick(&EN)),
            1 => format!("IMG_{i:05}.jpg"),
            _ => format!("{}{i}.png", rng.pick(&ZH)),
        };
        let rel = format!("{dir}/{name}");
        let landscape = rng.below(3) != 0;
        let (w, h) = if landscape {
            (4000, 3000)
        } else {
            (3000, 4000)
        };
        let n_colors = 1 + rng.below(6);
        let mut left = 255usize;
        let mut colors = Vec::new();
        for k in 0..n_colors {
            let share = if k + 1 == n_colors {
                left
            } else {
                rng.below(left / 2 + 1)
            };
            left -= share;
            colors.push((lab_of(&mut rng), share as u8));
        }
        colors.sort_by_key(|c| std::cmp::Reverse(c.1));
        let (b0, b1) = bases[i % CLUSTERS];
        let hash = (rng.below(20) != 0).then(|| (rng.flip(b0, 6), rng.flip(b1, 6)));
        let rec = Rec {
            rel: rel.clone(),
            size: 200_000 + rng.below(8_000_000) as u64,
            mtime_ms: 1_700_000_000_000 + rng.below(60_000_000_000) as i64,
            w,
            h,
            shot_ms: (rng.below(2) == 0)
                .then(|| 1_690_000_000_000 + rng.below(60_000_000_000) as i64),
            fmt: Some(if name.ends_with(".png") {
                Fmt::Png
            } else {
                Fmt::Jpeg
            }),
            flags: 0,
            camera: rng.below(4) as u16,
            colors,
            alpha_share: 0,
            hash,
            blake: Some([rng.next() as u8; 16]),
            stage: Stage::Featured,
        };
        ix.upsert(rec);
        let n_tags = rng.below(6);
        let mut tags: Vec<String> = Vec::new();
        for _ in 0..n_tags {
            let t = rng.pick(&TAGS).to_string();
            if !tags.contains(&t) {
                tags.push(t);
            }
        }
        let note = (rng.below(10) < 3).then(|| rng.pick(&NOTES).to_string());
        let rating = (rng.below(4) == 0).then(|| 1 + rng.below(5) as u8);
        if !tags.is_empty() || note.is_some() || rating.is_some() {
            ix.set_annot(
                &rel,
                AnnotLite {
                    tags,
                    rating,
                    note,
                    ..Default::default()
                },
            );
        }
        if rng.below(20) == 0 {
            ix.set_prompt(
                &rel,
                Some(
                    "masterpiece, best quality, 1girl, cyberpunk city at night, neon lights, rain"
                        .into(),
                ),
            );
        }
    }
    ix
}

fn clock() -> Clock {
    Clock {
        now_ms: 1_764_000_000_000,
        tz_offset_min: 480,
    }
}

fn join_rel(root: &Path, rel: &str) -> PathBuf {
    let mut p = root.to_path_buf();
    p.extend(rel.split('/'));
    p
}

/// 一次查询：编译、求值、排序、登记 `FileId`（与索引线程里 `query` 的那一段相同）。
fn run_once(
    ix: &Index,
    registry: &Registry,
    q: &SearchQuery,
    similar: Option<SimilarTarget>,
) -> usize {
    let c = compile_with(q, clock(), similar);
    let mut hits = eval_index(ix, &c, None, &[]).hits;
    rank(ix, &c, &mut hits);
    let ids: Vec<_> = hits
        .iter()
        .map(|h| registry.register(&join_rel(&ix.root, &ix.recs[h.rel_idx as usize].rel)))
        .collect();
    ids.len()
}

fn median(
    ix: &Index,
    registry: &Registry,
    q: &SearchQuery,
    similar: Option<SimilarTarget>,
) -> (Duration, usize) {
    let mut times = Vec::with_capacity(RUNS);
    let mut found = 0;
    for _ in 0..RUNS {
        let t = Instant::now();
        found = run_once(ix, registry, q, similar.clone());
        times.push(t.elapsed());
    }
    times.sort();
    (times[RUNS / 2], found)
}

fn query(v: serde_json::Value) -> SearchQuery {
    serde_json::from_value(v).unwrap()
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

#[test]
#[ignore]
fn search_50k() {
    let root = PathBuf::from("/Volumes/bench/素材库");
    let t = Instant::now();
    let ix = build(&root);
    println!("造 {N} 条记录：{:.0} ms", ms(t.elapsed()));
    let registry = Registry::default();

    // 文字：英文词、中文词、拼音首字母（会走拼音变体）。
    let mut text_worst = Duration::ZERO;
    for text in ["sunset", "日落", "rl"] {
        let (d, n) = median(
            &ix,
            &registry,
            &query(json!({"text": text, "scope": {"kind": "all"}})),
            None,
        );
        println!("文字 {text:?}：中位数 {:.1} ms，命中 {n}", ms(d));
        assert!(n > 0, "文字 {text:?} 应有命中");
        text_worst = text_worst.max(d);
    }
    // 只打印、不断言：几乎全部命中的宽查询（单个字母）。
    let (d, n) = median(
        &ix,
        &registry,
        &query(json!({"text": "a", "scope": {"kind": "all"}})),
        None,
    );
    println!("宽查询 \"a\"（只打印）：中位数 {:.1} ms，命中 {n}", ms(d));

    // 文字 + 颜色
    let q = query(json!({
        "text": "sunset",
        "scope": {"kind": "all"},
        "colors": [{"target": {"hex": "#e0457b"}, "closeness": 0.5, "minShare": 0.1}],
    }));
    let (color_d, n) = median(&ix, &registry, &q, None);
    println!("文字 + 颜色：中位数 {:.1} ms，命中 {n}", ms(color_d));
    let q = query(json!({
        "text": "",
        "scope": {"kind": "all"},
        "colors": [{"target": {"preset": "red"}, "closeness": 0.5, "minShare": 0.1}],
    }));
    let (d, n) = median(&ix, &registry, &q, None);
    println!("只有颜色（只打印）：中位数 {:.1} ms，命中 {n}", ms(d));

    // 相似：参照第 7 张（它所在的簇有约 500 张相近的）。
    let r = &ix.recs[ix.by_rel[&ix.recs[7].rel] as usize];
    let target = SimilarTarget {
        hash: r.hash.expect("第 7 张应有指纹"),
        aspect: r.w as f32 / r.h as f32,
        palette: gi::Palette {
            swatches: r
                .colors
                .iter()
                .map(|&(lab, share)| gi::Swatch {
                    lab: gi::unpack_lab(lab),
                    share: f32::from(share) / 255.0,
                })
                .collect(),
            alpha_share: 0.0,
        },
        exclude: Some((root.clone(), r.rel.clone())),
    };
    let q = query(json!({
        "text": "",
        "scope": {"kind": "all"},
        "similar": {"id": 1, "label": "ref"},
    }));
    let (similar_d, n) = median(&ix, &registry, &q, Some(target));
    println!("相似：中位数 {:.1} ms，命中 {n}", ms(similar_d));
    assert!(n > 100 && n <= SIMILAR_LIMIT, "相似命中 {n}");

    assert!(
        text_worst <= Duration::from_millis(200),
        "文字查询中位数 {:.1} ms 超过 200 ms",
        ms(text_worst)
    );
    assert!(
        color_d <= Duration::from_millis(300),
        "文字 + 颜色中位数 {:.1} ms 超过 300 ms",
        ms(color_d)
    );
    assert!(
        similar_d <= Duration::from_millis(500),
        "相似中位数 {:.1} ms 超过 500 ms",
        ms(similar_d)
    );
}

#[test]
#[ignore]
fn index_size() {
    let dir = tempfile::tempdir().unwrap();
    let root = PathBuf::from("/Volumes/bench/素材库");
    let ix = build(&root);
    let t = Instant::now();
    store::save(dir.path(), &ix).unwrap();
    println!("写出：{:.0} ms", ms(t.elapsed()));
    let name = store::file_name(&ix.kind, &ix.root);
    let glix = std::fs::metadata(dir.path().join(&name)).unwrap().len();
    let per = glix as f64 / N as f64;
    println!(".glix {glix} 字节，每张 {per:.1} 字节（提示词另存，不计）");

    let mut times = Vec::new();
    let mut loaded = 0;
    for _ in 0..RUNS {
        let t = Instant::now();
        let back = store::load(dir.path(), &ix.kind, &ix.root).expect("读回");
        times.push(t.elapsed());
        loaded = back.recs.len();
    }
    times.sort();
    println!("读入：中位数 {:.0} ms（{loaded} 条）", ms(times[RUNS / 2]));
    assert_eq!(loaded, N);
    assert!(glix / N as u64 <= 2048, "每张 {per:.1} 字节，超过 2 KB");
}
