//! 查重（设计 10.6）：一个素材库里的“完全相同”与“几乎相同”。
//!
//! 在命令的后台线程上算（不在主线程，也不占索引线程）：先向索引线程要这个库的记录快照，
//! 算完组再开一个搜索会话（[`SearchSession::open_fixed`](super::session::SearchSession::open_fixed)）。
//! 只读：图片与标注一个字节都不改；算出的内容哈希经消息交索引线程写回记录。
//!
//! - **完全相同**：先按大小分桶，桶内多于一张的才算 BLAKE3（`recover::hash_file`，前 16 字节）。
//!   大小为 0 的文件不参加。
//! - **几乎相同**：`pair_distance ≤ NEAR_DUP_MAX` 且宽高比相差不超过 `NEAR_DUP_RATIO`（按较大的那个比），
//!   用 11 段分块的多重索引找候选对，并查集成组。只有特征齐全（`Stage::Featured`）、有指纹
//!   （平的图没有）、宽高已知的记录参加；还没建好特征的、读不出的都跳过（设计没说，这里定为跳过）。
//!
//! 组内按像素数从大到小（同样大按相对路径）；组与组之间张数多的在前，再按第一张的像素数、相对路径。

use super::model::{Rec, Stage};
use super::worker::{Handle, SessionRow, join_rel};
use crate::catalog::events::OpenError;
use crate::catalog::scan::stamp_of;
use crate::library::recover::hash_file;
use glance_imaging as gi;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DupMode {
    Exact,
    Near,
}

/// 进度事件的最小间隔（做完的那一条总会发）。
const PROGRESS_EVERY: Duration = Duration::from_millis(100);
/// 几乎相同时每处理这么多张看一次取消、报一次进度。
const NEAR_STEP: usize = 256;

/// 完全相同要算哈希的记录：大小相同的多于一张、还没有哈希。
fn exact_buckets(recs: &[Rec]) -> Vec<Vec<u32>> {
    let mut by_size: HashMap<u64, Vec<u32>> = HashMap::new();
    for (i, r) in recs.iter().enumerate() {
        if r.size > 0 {
            by_size.entry(r.size).or_default().push(i as u32);
        }
    }
    let mut buckets: Vec<(u64, Vec<u32>)> =
        by_size.into_iter().filter(|(_, v)| v.len() > 1).collect();
    buckets.sort_unstable_by_key(|(size, _)| *size);
    buckets.into_iter().map(|(_, v)| v).collect()
}

/// [`exact_groups`] 要调 `hash_of` 的次数（进度的总数）。
pub fn exact_hash_count(recs: &[Rec]) -> u32 {
    exact_buckets(recs)
        .iter()
        .flatten()
        .filter(|&&i| recs[i as usize].blake.is_none())
        .count() as u32
}

/// 完全相同：按大小分桶，桶内多于一张的才取哈希（已有的直接用，没有的调 `hash_of`，算出的写回
/// `Rec.blake`）；`hash_of` 返回 `None` 的（读不出、期间变了、已取消）不参加。返回各组的记录下标。
pub fn exact_groups(
    recs: &mut [Rec],
    mut hash_of: impl FnMut(&Rec) -> Option<[u8; 16]>,
) -> Vec<Vec<u32>> {
    let mut groups = Vec::new();
    for bucket in exact_buckets(recs) {
        let mut by_hash: HashMap<[u8; 16], Vec<u32>> = HashMap::new();
        for i in bucket {
            let r = &mut recs[i as usize];
            if r.blake.is_none() {
                r.blake = hash_of(r);
            }
            if let Some(b) = r.blake {
                by_hash.entry(b).or_default().push(i);
            }
        }
        groups.extend(by_hash.into_values().filter(|g| g.len() > 1));
    }
    order(recs, &mut groups);
    groups
}

/// 指纹分成 11 段：第 `k` 段是第 `k*64/11` 到 `(k+1)*64/11` 位（5 或 6 位）。
const SEGMENTS: usize = 11;

fn segment(h: u64, k: usize) -> usize {
    let (lo, hi) = (k * 64 / SEGMENTS, (k + 1) * 64 / SEGMENTS);
    ((h >> lo) & ((1u64 << (hi - lo)) - 1)) as usize
}

fn near_eligible(r: &Rec) -> bool {
    r.stage == Stage::Featured && r.hash.is_some() && r.w > 0 && r.h > 0
}

/// 几乎相同里没参加的张数（还没建好特征、读不出、平的或宽高未知）。
pub fn near_skipped(recs: &[Rec]) -> u32 {
    recs.iter().filter(|r| !near_eligible(r)).count() as u32
}

fn aspect_close(a: &Rec, b: &Rec) -> bool {
    let (ra, rb) = (a.w as f32 / a.h as f32, b.w as f32 / b.h as f32);
    (ra - rb).abs() / ra.max(rb) <= gi::NEAR_DUP_RATIO
}

struct UnionFind(Vec<u32>);

impl UnionFind {
    fn find(&mut self, x: u32) -> u32 {
        let mut x = x;
        while self.0[x as usize] != x {
            let up = self.0[self.0[x as usize] as usize];
            self.0[x as usize] = up;
            x = up;
        }
        x
    }

    fn union(&mut self, a: u32, b: u32) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.0[a.max(b) as usize] = a.min(b);
        }
    }
}

/// 几乎相同：返回各组的记录下标。
pub fn near_groups(recs: &[Rec]) -> Vec<Vec<u32>> {
    near_groups_with(recs, &mut |_, _| true).unwrap_or_default()
}

/// 同 [`near_groups`]；每处理一段调一次 `tick(已处理, 总数)`，它返回假（取消）时返回 `None`。
///
/// 多重索引为什么不漏：距离是四种组合（A 整 / A 中 × B 整 / B 中）里汉明距离的最小值。
/// 若 `pair_distance(A, B) ≤ 10`，则至少有一种组合 (x, y) 的 `H(x, y) ≤ 10`。把 64 位分成互不相交的
/// 11 段，10 个不同的位最多落进 10 段，按鸽巢原理至少有一段 x 与 y 完全相同。每条记录的两枚指纹都
/// 按 11 段登记进索引，查的时候也用自己的两枚指纹逐段去查，所以 y 一定会在 (那一段, x 在那一段的值)
/// 的桶里被找到；候选再用 `pair_distance` 与宽高比核实。按顺序处理、查完再登记，每对只看一次。
pub fn near_groups_with(
    recs: &[Rec],
    tick: &mut dyn FnMut(u32, u32) -> bool,
) -> Option<Vec<Vec<u32>>> {
    let items: Vec<u32> = (0..recs.len() as u32)
        .filter(|&i| near_eligible(&recs[i as usize]))
        .collect();
    let total = items.len() as u32;
    // buckets[段][段值]：已登记的 `items` 下标。
    let mut buckets: Vec<Vec<Vec<u32>>> = vec![vec![Vec::new(); 64]; SEGMENTS];
    let mut uf = UnionFind((0..total).collect());
    // 本轮已看过的候选（值是查询方的下标加一），免得同一候选在多个桶里重复核实。
    let mut seen = vec![0u32; items.len()];
    for (n, &ri) in items.iter().enumerate() {
        if n % NEAR_STEP == 0 && !tick(n as u32, total) {
            return None;
        }
        let me = &recs[ri as usize];
        let Some((full, center)) = me.hash else {
            continue;
        };
        let n = n as u32;
        let probes: &[u64] = if full == center {
            &[full]
        } else {
            &[full, center]
        };
        for &q in probes {
            for (k, seg) in buckets.iter().enumerate() {
                for &m in &seg[segment(q, k)] {
                    if seen[m as usize] == n + 1 {
                        continue;
                    }
                    seen[m as usize] = n + 1;
                    if uf.find(m) == uf.find(n) {
                        continue;
                    }
                    let other = &recs[items[m as usize] as usize];
                    let Some(oh) = other.hash else { continue };
                    if gi::pair_distance((full, center), oh) <= gi::NEAR_DUP_MAX
                        && aspect_close(me, other)
                    {
                        uf.union(m, n);
                    }
                }
            }
        }
        for &h in probes {
            for (k, seg) in buckets.iter_mut().enumerate() {
                let b = &mut seg[segment(h, k)];
                if b.last() != Some(&n) {
                    b.push(n);
                }
            }
        }
    }
    if !tick(total, total) {
        return None;
    }
    let mut by_root: HashMap<u32, Vec<u32>> = HashMap::new();
    for n in 0..total {
        let r = uf.find(n);
        by_root.entry(r).or_default().push(items[n as usize]);
    }
    let mut groups: Vec<Vec<u32>> = by_root.into_values().filter(|g| g.len() > 1).collect();
    order(recs, &mut groups);
    Some(groups)
}

fn pixels(r: &Rec) -> u64 {
    u64::from(r.w) * u64::from(r.h)
}

/// 组内按像素数从大到小（同样大按相对路径）；组间张数多的在前，再按第一张的像素数、相对路径。
fn order(recs: &[Rec], groups: &mut [Vec<u32>]) {
    for g in groups.iter_mut() {
        g.sort_by(|&a, &b| {
            let (a, b) = (&recs[a as usize], &recs[b as usize]);
            pixels(b).cmp(&pixels(a)).then_with(|| a.rel.cmp(&b.rel))
        });
    }
    groups.sort_by(|a, b| {
        let (fa, fb) = (&recs[a[0] as usize], &recs[b[0] as usize]);
        b.len()
            .cmp(&a.len())
            .then_with(|| pixels(fb).cmp(&pixels(fa)))
            .then_with(|| fa.rel.cmp(&fb.rel))
    });
}

/// 一次查重要用的东西。`progress(已做, 总数)`：完全相同时数的是要算哈希的张数，几乎相同时是参加的张数。
pub struct Job<'a> {
    pub index: &'a Handle,
    /// 素材库 `uid`。
    pub uid: &'a str,
    pub mode: DupMode,
    pub cancel: &'a AtomicBool,
    pub progress: &'a (dyn Fn(u32, u32) + Sync),
}

/// 查重的结果：（记录，组号（从 1 起）），已按组与组内顺序排好；`cursor` 是取快照时的改名游标。
pub struct Found {
    pub rows: Vec<(SessionRow, u32)>,
    pub cursor: u64,
}

/// 节流的进度：两次之间至少隔 [`PROGRESS_EVERY`]，做完的那一条总会发。
struct Progress<'a> {
    emit: &'a (dyn Fn(u32, u32) + Sync),
    last: Option<Instant>,
}

impl Progress<'_> {
    fn report(&mut self, done: u32, total: u32) {
        let now = Instant::now();
        if done >= total || self.last.is_none_or(|t| t + PROGRESS_EVERY <= now) {
            self.last = Some(now);
            (self.emit)(done, total);
        }
    }
}

/// 算一个库的重复组，算完（且没被取消）再交 `open` 开会话。库不在索引里或离线 → `NotFound`；
/// 取消 → `Superseded`，`open` 不会被调用。完全相同时新算出的哈希无论是否取消都交索引线程写回。
pub fn run<T>(job: Job, open: impl FnOnce(Found) -> Result<T, OpenError>) -> Result<T, OpenError> {
    let cancelled = || job.cancel.load(Ordering::Relaxed);
    let snap = job.index.dup_snapshot(job.uid).ok_or(OpenError::NotFound)?;
    let mut recs = snap.recs;
    let mut progress = Progress {
        emit: job.progress,
        last: None,
    };
    let groups = match job.mode {
        DupMode::Exact => {
            let total = exact_hash_count(&recs);
            let had: Vec<bool> = recs.iter().map(|r| r.blake.is_some()).collect();
            progress.report(0, total);
            let mut done = 0;
            let groups = exact_groups(&mut recs, |r| {
                if cancelled() {
                    return None;
                }
                let h = hash_unchanged(&join_rel(&snap.root, &r.rel), r);
                done += 1;
                progress.report(done, total);
                h
            });
            let fresh = recs
                .iter()
                .zip(had)
                .filter(|(_, had)| !had)
                .filter_map(|(r, _)| Some((r.rel.clone(), r.size, r.mtime_ms, r.blake?)))
                .collect();
            job.index.set_blakes(job.uid, fresh);
            groups
        }
        DupMode::Near => near_groups_with(&recs, &mut |done, total| {
            progress.report(done, total);
            !cancelled()
        })
        .ok_or(OpenError::Superseded)?,
    };
    if cancelled() {
        return Err(OpenError::Superseded);
    }
    let rows = groups
        .iter()
        .enumerate()
        .flat_map(|(g, members)| members.iter().map(move |&i| (g as u32 + 1, i)))
        .map(|(g, i)| {
            let r = &recs[i as usize];
            let row = SessionRow {
                uid: job.uid.to_string(),
                rel: r.rel.clone(),
                path: join_rel(&snap.root, &r.rel),
                size: r.size,
                mtime_ms: r.mtime_ms,
                w: r.w,
                h: r.h,
                shot_ms: r.shot_ms,
            };
            (row, g)
        })
        .collect();
    open(Found {
        rows,
        cursor: snap.cursor,
    })
}

/// 文件的内容哈希；读之前与读之后大小、修改时间都得与记录一致（期间变了的哈希不可信，不用）。
fn hash_unchanged(path: &std::path::Path, r: &Rec) -> Option<[u8; 16]> {
    let same = |p| stamp_of(p).is_some_and(|s| s.size == r.size && s.mtime_ms == r.mtime_ms);
    if !same(path) {
        return None;
    }
    let h = hash_file(path)?;
    same(path).then_some(h)
}

/// 当前的查重（Tauri 托管）：新的查重取消旧的，`search_dup_cancel` 取消当前的。
#[derive(Default)]
pub struct DupState {
    cur: std::sync::Mutex<Option<std::sync::Arc<AtomicBool>>>,
}

impl DupState {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<std::sync::Arc<AtomicBool>>> {
        self.cur.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 开始一次查重：取消正在算的那一次，返回这一次的取消标志。
    pub fn begin(&self) -> std::sync::Arc<AtomicBool> {
        let flag = std::sync::Arc::new(AtomicBool::new(false));
        if let Some(old) = self.lock().replace(flag.clone()) {
            old.store(true, Ordering::Relaxed);
        }
        flag
    }

    /// 取消正在算的查重（没有时什么都不做）。
    pub fn cancel(&self) {
        if let Some(c) = self.lock().take() {
            c.store(true, Ordering::Relaxed);
        }
    }

    /// 这一次结束：仍是当前的那一次才清掉。
    pub fn end(&self, flag: &std::sync::Arc<AtomicBool>) {
        let mut cur = self.lock();
        if cur
            .as_ref()
            .is_some_and(|c| std::sync::Arc::ptr_eq(c, flag))
        {
            *cur = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::events::{CatalogEvent, Entry};
    use crate::catalog::reconcile::FsHint;
    use crate::catalog::registry::{FileId, Registry};
    use crate::decode::Decoder;
    use crate::library::LibraryRoot;
    use crate::library::model::LibraryId;
    use crate::library::recover::hash_file;
    use crate::search::build::{run_features, run_meta};
    use crate::search::model::Stage;
    use crate::search::session::{Ctx, Live, SearchSession};
    use crate::search::worker::{LibRoot, Runner};
    use crate::thumbs::ThumbCache;
    use glance_imaging::testkit::{color_blocks, similar_set};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    fn rec(rel: &str, size: u64, w: u32, h: u32) -> Rec {
        let mut r = Rec::listed(rel, size, 1);
        r.w = w;
        r.h = h;
        r.stage = Stage::Meta;
        r
    }

    fn rels(recs: &[Rec], groups: &[Vec<u32>]) -> Vec<Vec<String>> {
        groups
            .iter()
            .map(|g| g.iter().map(|&i| recs[i as usize].rel.clone()).collect())
            .collect()
    }

    #[test]
    fn exact_hashes_only_same_size_files_and_groups_identical_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let same = vec![7u8; 100];
        let mut other = vec![7u8; 100];
        other[50] = 8;
        let files: [(&str, &[u8], u32); 5] = [
            ("a.png", &same, 10),
            ("sub/b.png", &same, 30),
            ("c.png", &same, 20),
            ("d.png", &other, 40),
            ("e.png", &[1u8; 60], 50),
        ];
        let mut recs = Vec::new();
        for (rel, bytes, side) in files {
            let p = dir.path().join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, bytes).unwrap();
            recs.push(rec(rel, bytes.len() as u64, side, side));
        }
        let mut hashed = Vec::new();
        let groups = exact_groups(&mut recs, |r| {
            hashed.push(r.rel.clone());
            hash_file(&dir.path().join(&r.rel))
        });
        hashed.sort();
        assert_eq!(hashed, ["a.png", "c.png", "d.png", "sub/b.png"]);
        // 组内按像素数从大到小。
        assert_eq!(rels(&recs, &groups), [["sub/b.png", "c.png", "a.png"]]);
        // 算出的哈希写回记录；没算的不动。
        assert_eq!(recs[0].blake, hash_file(&dir.path().join("a.png")));
        assert!(recs[3].blake.is_some());
        assert_eq!(recs[4].blake, None);
        // 已有哈希的不再算。
        let mut again = 0;
        let groups = exact_groups(&mut recs, |_| {
            again += 1;
            None
        });
        assert_eq!(again, 0);
        assert_eq!(groups.len(), 1);
    }

    #[test]
    fn exact_groups_put_the_largest_group_first() {
        let mut recs = vec![
            rec("a1", 10, 1, 1),
            rec("a2", 10, 1, 1),
            rec("b1", 20, 9, 9),
            rec("b2", 20, 9, 9),
            rec("c1", 30, 1, 1),
            rec("c2", 30, 1, 1),
            rec("c3", 30, 1, 1),
        ];
        let groups = exact_groups(&mut recs, |r| Some([r.rel.as_bytes()[0]; 16]));
        assert_eq!(
            rels(&recs, &groups),
            vec![vec!["c1", "c2", "c3"], vec!["b1", "b2"], vec!["a1", "a2"]]
        );
    }

    /// 用真实的流水线（读文件头、解小图、算指纹）把样张建成记录。
    fn featured(dir: &Path, files: &[(String, Vec<u8>)]) -> Vec<Rec> {
        let thumbs = ThumbCache::new(dir.join("cache"));
        files
            .iter()
            .map(|(name, bytes)| {
                let p = dir.join(name);
                std::fs::write(&p, bytes).unwrap();
                let mut r = run_meta(&p).unwrap().rec;
                r.rel = name.clone();
                let f = run_features(&p, &thumbs, Decoder::SYSTEM).unwrap();
                r.hash = f.hash;
                r.stage = f.stage;
                r
            })
            .collect()
    }

    #[test]
    fn near_groups_a_photo_with_its_jpg_and_half_size_but_not_distractors() {
        let dir = tempfile::tempdir().unwrap();
        let set = similar_set(7);
        let files: Vec<(String, Vec<u8>)> = set
            .into_iter()
            .filter(|(n, _)| {
                ["b00_orig.png", "b00_jpg.jpg", "b00_half.png"].contains(&n.as_str())
                    || (n.starts_with('d') && n.as_str() < "d080")
            })
            .collect();
        assert_eq!(files.len(), 83);
        let recs = featured(dir.path(), &files);
        assert!(recs.iter().all(|r| r.stage == Stage::Featured));
        let groups = near_groups(&recs);
        let got = rels(&recs, &groups);
        assert_eq!(got.len(), 1, "{got:?}");
        let mut g = got[0].clone();
        // 组内第一张像素最多（原图与 JPG 一样大，缩半的排最后）。
        assert_eq!(g[2], "b00_half.png");
        g.sort();
        assert_eq!(g, ["b00_half.png", "b00_jpg.jpg", "b00_orig.png"]);
    }

    /// 简单的伪随机数（测试用，固定种子）。
    fn rnd(s: &mut u64) -> u64 {
        *s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = *s;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn flip(mut h: u64, bits: u32, s: &mut u64) -> u64 {
        let mut done = 0;
        while done < bits {
            let b = 1u64 << (rnd(s) % 64);
            if h & b == 0 {
                h |= b;
                done += 1;
            } else {
                h &= !b;
                done += 1;
            }
        }
        h
    }

    /// 两两比较的参照实现：分组结果（成员集合）应与多重索引完全一致。
    fn brute(recs: &[Rec]) -> Vec<Vec<u32>> {
        let n = recs.len();
        let mut parent: Vec<usize> = (0..n).collect();
        fn find(p: &mut [usize], x: usize) -> usize {
            let mut x = x;
            while p[x] != x {
                x = p[x];
            }
            x
        }
        for i in 0..n {
            for j in i + 1..n {
                let (a, b) = (&recs[i], &recs[j]);
                let (Some(ha), Some(hb)) = (a.hash, b.hash) else {
                    continue;
                };
                let (ra, rb) = (a.w as f32 / a.h as f32, b.w as f32 / b.h as f32);
                if glance_imaging::pair_distance(ha, hb) <= glance_imaging::NEAR_DUP_MAX
                    && (ra - rb).abs() / ra.max(rb) <= glance_imaging::NEAR_DUP_RATIO
                {
                    let (x, y) = (find(&mut parent, i), find(&mut parent, j));
                    parent[x] = y;
                }
            }
        }
        let mut by: std::collections::BTreeMap<usize, Vec<u32>> = Default::default();
        for i in 0..n {
            let r = find(&mut parent, i);
            by.entry(r).or_default().push(i as u32);
        }
        let mut out: Vec<Vec<u32>> = by.into_values().filter(|g| g.len() > 1).collect();
        out.sort();
        out
    }

    #[test]
    fn near_multi_index_finds_every_pair_the_brute_force_finds() {
        let mut s = 42u64;
        let mut recs = Vec::new();
        for b in 0..60 {
            let full = rnd(&mut s);
            let center = flip(full, 6, &mut s);
            for v in 0..4 {
                // 变体：整幅或中间与底图差 0..=14 位（跨过阈值两侧）；有的只有交叉组合够近。
                let k = (rnd(&mut s) % 15) as u32;
                let (f, c) = if v % 2 == 0 {
                    (flip(full, k, &mut s), flip(center, 20, &mut s))
                } else {
                    (flip(full, 25, &mut s), flip(full, k, &mut s))
                };
                let mut r = rec(&format!("b{b}_{v}"), 1, 100, 75 + (v % 3));
                r.hash = Some((f, c));
                r.stage = Stage::Featured;
                recs.push(r);
            }
            let mut r = rec(&format!("b{b}_base"), 1, 100, 75);
            r.hash = Some((full, center));
            r.stage = Stage::Featured;
            recs.push(r);
        }
        // 宽高比差太多的不入组。
        let mut wide = rec("wide", 1, 200, 75);
        wide.hash = recs[4].hash;
        wide.stage = Stage::Featured;
        recs.push(wide);
        let want = brute(&recs);
        assert!(want.len() > 20, "样本里应有不少组：{}", want.len());
        let mut got: Vec<Vec<u32>> = near_groups(&recs)
            .into_iter()
            .map(|mut g| {
                g.sort();
                g
            })
            .collect();
        got.sort();
        assert_eq!(got, want);
        assert!(
            !got.iter()
                .flatten()
                .any(|&i| recs[i as usize].rel == "wide")
        );
    }

    /// 5 万张随机指纹的几乎相同分组计时。
    /// `cargo test --release -p glance near_groups_timing_50k -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn near_groups_timing_50k() {
        let mut s = 7u64;
        let recs: Vec<Rec> = (0..50_000)
            .map(|i| {
                let mut r = rec(&format!("{i}"), 1, 100, 75);
                let h = rnd(&mut s);
                r.hash = Some((h, flip(h, 6, &mut s)));
                r.stage = Stage::Featured;
                r
            })
            .collect();
        let t0 = Instant::now();
        let groups = near_groups(&recs);
        println!(
            "near_groups_timing_50k: {:.0} ms，{} 组",
            t0.elapsed().as_secs_f64() * 1000.0,
            groups.len()
        );
    }

    #[test]
    fn near_skips_records_without_features() {
        let mut a = rec("a", 1, 10, 10);
        a.hash = Some((5, 5));
        a.stage = Stage::Featured;
        // 还没建好特征的、读不出的、平的（没有指纹）都不参加。
        let mut b = rec("b", 1, 10, 10);
        b.hash = Some((5, 5));
        b.stage = Stage::Meta;
        let mut c = rec("c", 1, 10, 10);
        c.stage = Stage::Featured;
        let mut d = rec("d", 1, 10, 10);
        d.hash = Some((5, 5));
        d.stage = Stage::Unreadable;
        assert!(near_groups(&[a.clone(), b, c, d]).is_empty());
        let mut e = a.clone();
        e.rel = "e".into();
        assert_eq!(near_groups(&[a, e]), [vec![0, 1]]);
    }

    #[test]
    fn mode_deserializes_from_lowercase() {
        let m: DupMode = serde_json::from_str(r#""exact""#).unwrap();
        assert_eq!(m, DupMode::Exact);
        let m: DupMode = serde_json::from_str(r#""near""#).unwrap();
        assert_eq!(m, DupMode::Near);
    }

    struct World {
        _dir: tempfile::TempDir,
        base: PathBuf,
        registry: Arc<Registry>,
        index: Handle,
        live: Arc<Live>,
        events: Arc<Mutex<Vec<CatalogEvent>>>,
        libs: Vec<LibraryRoot>,
    }

    impl World {
        /// 一个素材库 `lib`：三份相同字节（不同名）、一份同大小不同内容、一份别的大小。索引建完才返回。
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
            let live = Arc::new(Live::default());
            let to_live = live.clone();
            let index = Handle::start_with(
                base.join("cache"),
                registry.clone(),
                runner,
                2,
                Duration::from_secs(5),
                Box::new(move |e| {
                    if let crate::search::events::SearchEvent::Changed { roots } = &e {
                        to_live.changed(roots);
                    }
                }),
            );
            let red = color_blocks(32, 16, &[([200, 10, 10, 255], 1.0)]);
            let blue = color_blocks(32, 16, &[([10, 10, 200, 255], 1.0)]);
            assert_eq!(red.len(), blue.len(), "同大小不同内容");
            let big = color_blocks(64, 32, &[([10, 200, 10, 255], 1.0)]);
            for (rel, bytes) in [
                ("lib/one.png", &red),
                ("lib/sub/two.png", &red),
                ("lib/three.png", &red),
                ("lib/blue.png", &blue),
                ("lib/big.png", &big),
            ] {
                let p = base.join(rel);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, bytes).unwrap();
            }
            let libs = vec![LibraryRoot {
                id: LibraryId(1),
                uid: "L".into(),
                root: base.join("lib"),
            }];
            index.libraries(vec![LibRoot {
                id: 1,
                uid: "L".into(),
                root: base.join("lib"),
                online: true,
            }]);
            let end = Instant::now() + Duration::from_secs(30);
            loop {
                let st = index.status();
                if st.total == 5 && st.indexed == 5 {
                    break;
                }
                assert!(Instant::now() < end, "索引没建完：{st:?}");
                std::thread::sleep(Duration::from_millis(10));
            }
            World {
                _dir: dir,
                base,
                registry,
                index,
                live,
                events: Arc::default(),
                libs,
            }
        }

        fn ctx(&self, generation: u32) -> Ctx {
            let sink = self.events.clone();
            Ctx {
                generation,
                cancel: Arc::new(AtomicBool::new(false)),
                registry: self.registry.clone(),
                index: self.index.clone(),
                library: crate::library::Handle::recording().0,
                emit: Box::new(move |e| sink.lock().unwrap().push(e)),
                emit_search: Box::new(|_| {}),
                delay: Duration::from_millis(20),
                similar: Arc::new(|_| None),
            }
        }

        fn id(&self, rel: &str) -> u32 {
            self.registry.register(&self.base.join(rel)).0
        }

        fn entries(&self) -> Vec<Entry> {
            self.events
                .lock()
                .unwrap()
                .iter()
                .flat_map(|e| match e {
                    CatalogEvent::Batch { entries, .. } => entries.clone(),
                    _ => Vec::new(),
                })
                .collect()
        }
    }

    #[test]
    fn exact_run_opens_a_session_with_group_numbers_and_writes_hashes_back() {
        let w = World::new();
        let progress: Mutex<Vec<(u32, u32)>> = Mutex::default();
        let cancel = AtomicBool::new(false);
        let report = |d: u32, t: u32| progress.lock().unwrap().push((d, t));
        let (s, _) = run(
            Job {
                index: &w.index,
                uid: "L",
                mode: DupMode::Exact,
                cancel: &cancel,
                progress: &report,
            },
            |found| {
                SearchSession::open_fixed(
                    w.ctx(3),
                    w.libs.clone(),
                    LibraryId(1),
                    found.rows,
                    found.cursor,
                )
            },
        )
        .unwrap();
        let mut got: Vec<(String, Option<u32>)> = w
            .entries()
            .into_iter()
            .map(|e| (e.rel_path, e.dup))
            .collect();
        got.sort();
        assert_eq!(
            got,
            [
                ("lib/one.png".to_string(), Some(1)),
                ("lib/sub/two.png".to_string(), Some(1)),
                ("lib/three.png".to_string(), Some(1)),
            ]
        );
        // 进度：同大小的 4 张要算，最后一条是做完。
        assert_eq!(progress.lock().unwrap().last(), Some(&(4, 4)));
        // 哈希经索引线程写回（大小与修改时间没变的才写）。
        let snap = w.index.dup_snapshot("L").unwrap();
        let mut with_blake: Vec<&str> = snap
            .recs
            .iter()
            .filter(|r| r.blake.is_some())
            .map(|r| r.rel.as_str())
            .collect();
        with_blake.sort();
        assert_eq!(
            with_blake,
            ["blue.png", "one.png", "sub/two.png", "three.png"]
        );
        // 快照：文件被删照常 `removed`，不重算。
        let (tx, rx) = std::sync::mpsc::channel();
        w.live.set(3, tx);
        std::thread::spawn(move || s.run(rx));
        w.events.lock().unwrap().clear();
        let two = w.base.join("lib/sub/two.png");
        std::fs::remove_file(&two).unwrap();
        w.index.hints(vec![FsHint::Touched(two)]);
        let gone = w.id("lib/sub/two.png");
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let ev = w.events.lock().unwrap().clone();
            if ev
                .iter()
                .any(|e| matches!(e, CatalogEvent::Removed { ids, .. } if ids.contains(&gone)))
            {
                assert!(w.entries().is_empty(), "不重算、不加新图：{ev:?}");
                break;
            }
            assert!(Instant::now() < end, "等不到 removed：{ev:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(w.registry.path(FileId(gone)).is_some());
    }

    #[test]
    fn exact_entries_come_in_group_order_by_score() {
        let w = World::new();
        let cancel = AtomicBool::new(false);
        run(
            Job {
                index: &w.index,
                uid: "L",
                mode: DupMode::Exact,
                cancel: &cancel,
                progress: &|_, _| {},
            },
            |found| {
                assert_eq!(found.rows.len(), 3);
                assert!(found.rows.iter().all(|(_, g)| *g == 1));
                SearchSession::open_fixed(
                    w.ctx(4),
                    w.libs.clone(),
                    LibraryId(1),
                    found.rows,
                    found.cursor,
                )
            },
        )
        .unwrap();
        let mut scores: Vec<u32> = w.entries().iter().map(|e| e.score.unwrap()).collect();
        scores.sort();
        assert_eq!(scores, [1, 2, 3]);
    }

    #[test]
    fn a_cancelled_run_opens_no_session() {
        let w = World::new();
        let cancel = AtomicBool::new(false);
        // 第一张算完就取消。
        let report = |d: u32, _t: u32| {
            if d >= 1 {
                cancel.store(true, Ordering::Relaxed);
            }
        };
        let mut opened = false;
        let r = run(
            Job {
                index: &w.index,
                uid: "L",
                mode: DupMode::Exact,
                cancel: &cancel,
                progress: &report,
            },
            |_| {
                opened = true;
                Ok(())
            },
        );
        assert!(matches!(r, Err(OpenError::Superseded)));
        assert!(!opened);
        assert!(w.events.lock().unwrap().is_empty());
        // 近似模式同样。
        let cancel = AtomicBool::new(true);
        let r = run(
            Job {
                index: &w.index,
                uid: "L",
                mode: DupMode::Near,
                cancel: &cancel,
                progress: &|_, _| {},
            },
            |_| Ok(()),
        );
        assert!(matches!(r, Err(OpenError::Superseded)));
    }

    #[test]
    fn an_unknown_library_is_not_found() {
        let w = World::new();
        let cancel = AtomicBool::new(false);
        let r = run(
            Job {
                index: &w.index,
                uid: "nope",
                mode: DupMode::Exact,
                cancel: &cancel,
                progress: &|_, _| {},
            },
            |_| Ok(()),
        );
        assert!(matches!(r, Err(OpenError::NotFound)));
    }
}
