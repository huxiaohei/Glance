//! 外部图（拖入的路径、剪贴板）的相似查询、取色、可选项统计（设计 7.3、10.1、10.2）。
//!
//! 外部图只在内存里算特征：不写盘、不复制、不进索引。

use super::build::small_from_bytes;
use super::model::{Fmt, Index, Rec, Stage};
use super::query::{self, SimilarCond, SimilarTarget};
use super::worker::Handle;
use crate::catalog::registry::Registry;
use crate::catalog::scan::is_image_path;
use crate::catalog::source::read_image;
use crate::clip::{self, ClipContent, ClipImage, ClipSource};
use crate::decode::Decoder;
use crate::thumbs::{ThumbCache, Tier};
use glance_imaging as gi;
use serde::Serialize;
use std::collections::{BTreeMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// 进程内至多留这么多个外部图的特征（最近的）。
pub const PROBE_KEEP: usize = 4;
/// 外部图文件的大小上限：与浏览器扩展收集的单张上限同一个值。
const MAX_PROBE_BYTES: u64 = crate::collect::proto::MAX_IMAGE;
/// 查相似与取色用的小图长边（与缩略图 S 档一致）。
const SMALL_EDGE: u32 = 320;
/// 取色时放行的缓存缩略图像素上限。
const PICK_MAX_PIXELS: u64 = 64 << 20;

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ProbeError {
    /// 不是受支持的图片（扩展名不对，或剪贴板里的文件里没有图片）。
    NotImage,
    /// 读不出，或画面没有结构、不能拿来查相似。
    Unreadable,
    /// 剪贴板里没有图片。
    Empty,
}

/// 一张外部图的特征：整幅与中间的指纹、宽高比、主色板。
#[derive(Clone, Debug)]
pub struct ProbeFeat {
    pub hash: (u64, u64),
    pub aspect: f32,
    pub palette: gi::Palette,
}

impl ProbeFeat {
    fn target(&self, exclude: Option<(PathBuf, String)>) -> SimilarTarget {
        SimilarTarget {
            hash: self.hash,
            aspect: self.aspect,
            palette: self.palette.clone(),
            exclude,
        }
    }
}

#[derive(Default)]
struct Probes {
    next: u32,
    items: VecDeque<(u32, ProbeFeat)>,
}

/// 外部图特征的内存仓库，至多留 [`PROBE_KEEP`] 个，满了挤掉最早的。
#[derive(Default)]
pub struct ProbeStore(Mutex<Probes>);

impl ProbeStore {
    /// 存入，返回 `probe` 号（从 1 起，不重复）。
    pub fn put(&self, f: ProbeFeat) -> u32 {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        g.next += 1;
        let id = g.next;
        g.items.push_back((id, f));
        while g.items.len() > PROBE_KEEP {
            g.items.pop_front();
        }
        id
    }

    pub fn get(&self, id: u32) -> Option<ProbeFeat> {
        let g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        g.items
            .iter()
            .find(|(i, _)| *i == id)
            .map(|(_, f)| f.clone())
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProbeOk {
    pub probe: u32,
    /// 文件的文件名；剪贴板图为空（显示名由前端按界面语言给）。
    pub label: String,
    pub kind: ProbeKind,
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ProbeKind {
    File,
    Clipboard,
}

fn feat_of_small(small: &gi::Decoded) -> Option<ProbeFeat> {
    if small.width == 0 || small.height == 0 {
        return None;
    }
    let f = catch_unwind(AssertUnwindSafe(|| {
        gi::features(gi::RgbaView {
            width: small.width,
            height: small.height,
            data: &small.rgba,
        })
    }))
    .ok()?;
    // 纯色等没有结构的图指纹只是噪声。
    if f.flat {
        return None;
    }
    Some(ProbeFeat {
        hash: (f.hash_full, f.hash_center),
        aspect: small.width as f32 / small.height as f32,
        palette: f.palette,
    })
}

/// 读一个图片文件的特征（只读，不写缓存）：不是图片扩展名 `NotImage`，读不出或解不出 `Unreadable`。
pub fn feat_of_file(path: &Path, decoder: Decoder) -> Result<ProbeFeat, ProbeError> {
    if !is_image_path(path) {
        return Err(ProbeError::NotImage);
    }
    // 拖入的路径不可信：只收普通文件（目录、管道不读，免得阻塞），并限制大小。
    let meta = std::fs::metadata(path).map_err(|_| ProbeError::Unreadable)?;
    if !meta.is_file() || meta.len() > MAX_PROBE_BYTES {
        return Err(ProbeError::Unreadable);
    }
    let bytes = read_image(path).map_err(|_| ProbeError::Unreadable)?.bytes;
    let small = catch_unwind(AssertUnwindSafe(|| small_from_bytes(&bytes, decoder)))
        .ok()
        .flatten()
        .ok_or(ProbeError::Unreadable)?;
    feat_of_small(&small).ok_or(ProbeError::Unreadable)
}

pub fn probe_path(
    store: &ProbeStore,
    path: &Path,
    decoder: Decoder,
) -> Result<ProbeOk, ProbeError> {
    let feat = feat_of_file(path, decoder)?;
    let label = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    Ok(ProbeOk {
        probe: store.put(feat),
        label,
        kind: ProbeKind::File,
    })
}

/// 面积平均缩到长边 ≤ [`SMALL_EDGE`]（已够小的原样用）。
fn shrink(img: &ClipImage) -> Option<gi::Decoded> {
    let (w, h) = (img.width as usize, img.height as usize);
    if w == 0 || h == 0 || img.rgba.len() != w.checked_mul(h)?.checked_mul(4)? {
        return None;
    }
    let long = w.max(h);
    let edge = SMALL_EDGE as usize;
    if long <= edge {
        return Some(gi::Decoded {
            width: img.width,
            height: img.height,
            rgba: img.rgba.clone(),
        });
    }
    let (dw, dh) = ((w * edge / long).max(1), (h * edge / long).max(1));
    let mut out = Vec::with_capacity(dw * dh * 4);
    for dy in 0..dh {
        let (y0, y1) = (dy * h / dh, ((dy + 1) * h / dh).max(dy * h / dh + 1));
        for dx in 0..dw {
            let (x0, x1) = (dx * w / dw, ((dx + 1) * w / dw).max(dx * w / dw + 1));
            let mut sum = [0u64; 4];
            for y in y0..y1 {
                for x in x0..x1 {
                    let p = (y * w + x) * 4;
                    for (c, s) in sum.iter_mut().enumerate() {
                        *s += u64::from(img.rgba[p + c]);
                    }
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as u64;
            out.extend(sum.iter().map(|s| (s / n) as u8));
        }
    }
    Some(gi::Decoded {
        width: dw as u32,
        height: dh as u32,
        rgba: out,
    })
}

/// 用户点击时读一次剪贴板：第一个图片文件，否则位图。
pub fn probe_clipboard(
    store: &ProbeStore,
    src: &mut dyn ClipSource,
    decoder: Decoder,
) -> Result<ProbeOk, ProbeError> {
    match clip::read(src).map_err(|_| ProbeError::Unreadable)? {
        ClipContent::Empty => Err(ProbeError::Empty),
        ClipContent::Files(list) => {
            let first = list
                .iter()
                .find(|p| is_image_path(p))
                .ok_or(ProbeError::NotImage)?;
            probe_path(store, first, decoder)
        }
        ClipContent::Image(img) => {
            if u64::from(img.width) * u64::from(img.height) > crate::system::CLIPBOARD_MAX_PIXELS {
                return Err(ProbeError::Unreadable);
            }
            let feat = shrink(&img)
                .and_then(|s| feat_of_small(&s))
                .ok_or(ProbeError::Unreadable)?;
            Ok(ProbeOk {
                probe: store.put(feat),
                label: String::new(),
                kind: ProbeKind::Clipboard,
            })
        }
    }
}

/// 取一张图在 (x, y)（缩略图内的比例 0..1，夹在范围内）处的颜色 `#RRGGBB`：先 320 档缩略图缓存，
/// 没有就现解一张小图（只读，不写缓存）。该点透明或读不出返回 `None`。
pub fn pick_at(
    path: &Path,
    cache: &ThumbCache,
    decoder: Decoder,
    x: f32,
    y: f32,
) -> Option<String> {
    let cached = ThumbCache::key_for_file(path, Tier::S)
        .and_then(|k| cache.get(&k))
        .and_then(|webp| {
            catch_unwind(AssertUnwindSafe(|| {
                gi::decode_rgba(&webp, PICK_MAX_PIXELS).ok()
            }))
            .ok()
            .flatten()
        });
    let small = match cached {
        Some(s) => s,
        None => {
            let bytes = read_image(path).ok()?.bytes;
            catch_unwind(AssertUnwindSafe(|| small_from_bytes(&bytes, decoder)))
                .ok()
                .flatten()?
        }
    };
    if small.width == 0 || small.height == 0 {
        return None;
    }
    let at = |t: f32, n: u32| {
        let t = if t.is_finite() {
            t.clamp(0.0, 1.0)
        } else {
            0.0
        };
        ((t * (n - 1) as f32).round() as usize).min(n as usize - 1)
    };
    let (px, py) = (at(x, small.width), at(y, small.height));
    let i = (py * small.width as usize + px) * 4;
    let p = small.rgba.get(i..i + 4)?;
    (p[3] >= 128).then(|| format!("#{:02X}{:02X}{:02X}", p[0], p[1], p[2]))
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ColorShare {
    pub hex: String,
    pub share: f32,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FeatureInfo {
    pub colors: Vec<ColorShare>,
    pub alpha_share: f32,
}

/// 索引里这条记录的主色与透明占比；特征还没建好时 `None`。
pub fn features_of(rec: &Rec) -> Option<FeatureInfo> {
    if rec.stage != Stage::Featured {
        return None;
    }
    let colors = rec
        .colors
        .iter()
        .map(|&(lab, share)| {
            let [r, g, b] = gi::oklab_to_srgb(gi::unpack_lab(lab));
            ColorShare {
                hex: format!("#{r:02X}{g:02X}{b:02X}"),
                share: f32::from(share) / 255.0,
            }
        })
        .collect();
    Some(FeatureInfo {
        colors,
        alpha_share: f32::from(rec.alpha_share) / 255.0,
    })
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct FormatCount {
    pub key: String,
    pub count: u32,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct NameCount {
    pub name: String,
    pub count: u32,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Facets {
    pub formats: Vec<FormatCount>,
    pub cameras: Vec<NameCount>,
    pub domains: Vec<NameCount>,
}

fn fmt_key(f: Fmt) -> String {
    serde_json::to_value(f)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

/// 跨索引累计可选项计数。
#[derive(Default)]
pub struct FacetAcc {
    formats: BTreeMap<String, u32>,
    cameras: BTreeMap<String, u32>,
    domains: BTreeMap<String, u32>,
}

impl FacetAcc {
    /// 把一个索引在范围（目录前缀、排除的子树、是否只看直接下级）里的记录计入。
    pub fn add(&mut self, ix: &Index, prefix: Option<&str>, exclude: &[String], direct: bool) {
        let parent = prefix.unwrap_or("").trim_end_matches('/');
        for (rec, f) in ix.recs.iter().zip(&ix.folded) {
            if prefix.is_some_and(|p| !query::under(&rec.rel, p))
                || exclude.iter().any(|p| query::under(&rec.rel, p))
                || (direct && rec.rel.rsplit_once('/').map_or("", |(d, _)| d) != parent)
            {
                continue;
            }
            if let Some(fmt) = rec.fmt {
                *self.formats.entry(fmt_key(fmt)).or_default() += 1;
            }
            if rec.camera > 0
                && let Some(name) = ix.cameras.get(rec.camera as usize - 1)
            {
                *self.cameras.entry(name.clone()).or_default() += 1;
            }
            let mut hosts: Vec<&String> = f.hosts.iter().collect();
            hosts.sort();
            hosts.dedup();
            for h in hosts {
                *self.domains.entry(h.clone()).or_default() += 1;
            }
        }
    }

    pub fn finish(self) -> Facets {
        fn sorted(m: BTreeMap<String, u32>) -> Vec<(String, u32)> {
            let mut v: Vec<(String, u32)> = m.into_iter().collect();
            v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            v
        }
        let names = |m| {
            sorted(m)
                .into_iter()
                .map(|(name, count)| NameCount { name, count })
                .collect()
        };
        Facets {
            formats: sorted(self.formats)
                .into_iter()
                .map(|(key, count)| FormatCount { key, count })
                .collect(),
            cameras: names(self.cameras),
            domains: names(self.domains),
        }
    }
}

/// 把查询里的 `similar` 换成参照图的特征：`{probe}` 取内存里的外部图特征；`{id}` 取索引里的特征，
/// 索引里没有（还没建到、不在任何索引里）就现从文件算（只读）。取不到时 `None`。
pub struct SimilarResolver {
    pub registry: Arc<Registry>,
    pub index: Handle,
    pub probes: Arc<ProbeStore>,
    pub decoder: Decoder,
}

impl SimilarResolver {
    pub fn resolve(&self, cond: &SimilarCond) -> Option<SimilarTarget> {
        match cond {
            SimilarCond::Probe { probe, .. } => self.probes.get(*probe).map(|f| f.target(None)),
            SimilarCond::Id { id, .. } => {
                let path = self.registry.path(*id)?;
                let found = self.index.rec_of(path.clone());
                let exclude = found
                    .as_ref()
                    .map(|(root, r)| (root.clone(), r.rel.clone()));
                if let Some((_, r)) = &found
                    && r.stage == Stage::Featured
                    && let Some(hash) = r.hash
                    && r.h > 0
                {
                    return Some(SimilarTarget {
                        hash,
                        aspect: r.w as f32 / r.h as f32,
                        palette: query::palette_of(r),
                        exclude,
                    });
                }
                feat_of_file(&path, self.decoder)
                    .ok()
                    .map(|f| f.target(exclude))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::{ClipImage, FakeClip, Unreadable};
    use crate::decode::Decoder;
    use crate::search::model::{Fmt, Index, Rec, RootKind};
    use crate::thumbs::ThumbCache;
    use glance_imaging::testkit::color_blocks;
    use std::path::{Path, PathBuf};

    fn base_png() -> Vec<u8> {
        color_blocks(
            64,
            48,
            &[
                ([200, 20, 20, 255], 0.5),
                ([20, 20, 200, 255], 0.3),
                ([20, 200, 20, 255], 0.2),
            ],
        )
    }

    fn cache() -> (tempfile::TempDir, ThumbCache) {
        let d = tempfile::tempdir().unwrap();
        let c = ThumbCache::new(d.path().join("thumbs"));
        (d, c)
    }

    fn files_in(dir: &Path) -> Vec<PathBuf> {
        let mut v = walk(dir);
        v.sort();
        v
    }

    fn walk(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let Ok(rd) = std::fs::read_dir(dir) else {
            return out;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk(&p));
            } else {
                out.push(p);
            }
        }
        out
    }

    #[test]
    fn probe_path_keeps_features_in_memory_and_writes_nothing() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("底图.png");
        std::fs::write(&p, base_png()).unwrap();
        let (cd, _c) = cache();
        let store = ProbeStore::default();
        let before = files_in(d.path());
        let ok = probe_path(&store, &p, Decoder::SYSTEM).unwrap();
        assert_eq!(ok.label, "底图.png");
        assert_eq!(ok.kind, ProbeKind::File);
        let f = store.get(ok.probe).unwrap();
        assert!((f.aspect - 64.0 / 48.0).abs() < 0.05);
        assert!(!f.palette.swatches.is_empty());
        assert_eq!(files_in(d.path()), before);
        assert!(files_in(cd.path()).is_empty());
    }

    #[test]
    fn probe_path_errors() {
        let d = tempfile::tempdir().unwrap();
        let store = ProbeStore::default();
        let txt = d.path().join("a.txt");
        std::fs::write(&txt, b"hello").unwrap();
        assert_eq!(
            probe_path(&store, &txt, Decoder::SYSTEM).unwrap_err(),
            ProbeError::NotImage
        );
        let bad = d.path().join("bad.png");
        std::fs::write(&bad, b"not a png").unwrap();
        assert_eq!(
            probe_path(&store, &bad, Decoder::SYSTEM).unwrap_err(),
            ProbeError::Unreadable
        );
        let gone = d.path().join("gone.png");
        assert_eq!(
            probe_path(&store, &gone, Decoder::SYSTEM).unwrap_err(),
            ProbeError::Unreadable
        );
        // 纯色图没有结构，不能拿来查相似。
        let flat = d.path().join("flat.png");
        std::fs::write(&flat, color_blocks(32, 32, &[([9, 9, 9, 255], 1.0)])).unwrap();
        assert_eq!(
            probe_path(&store, &flat, Decoder::SYSTEM).unwrap_err(),
            ProbeError::Unreadable
        );
    }

    #[test]
    fn probe_path_rejects_directories_and_oversized_files() {
        let d = tempfile::tempdir().unwrap();
        let store = ProbeStore::default();
        let dir = d.path().join("folder.png");
        std::fs::create_dir(&dir).unwrap();
        assert_eq!(
            probe_path(&store, &dir, Decoder::SYSTEM).unwrap_err(),
            ProbeError::Unreadable
        );
        let big = d.path().join("big.png");
        let f = std::fs::File::create(&big).unwrap();
        f.set_len(MAX_PROBE_BYTES + 1).unwrap();
        assert_eq!(
            probe_path(&store, &big, Decoder::SYSTEM).unwrap_err(),
            ProbeError::Unreadable
        );
    }

    #[test]
    fn probe_ok_serializes_kind_in_camel_case() {
        let v = serde_json::to_value(ProbeOk {
            probe: 1,
            label: String::new(),
            kind: ProbeKind::Clipboard,
        })
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({"probe": 1, "label": "", "kind": "clipboard"})
        );
    }

    #[test]
    fn the_fifth_probe_evicts_the_first() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.png");
        std::fs::write(&p, base_png()).unwrap();
        let store = ProbeStore::default();
        let ids: Vec<u32> = (0..PROBE_KEEP + 1)
            .map(|_| probe_path(&store, &p, Decoder::SYSTEM).unwrap().probe)
            .collect();
        assert!(store.get(ids[0]).is_none());
        for id in &ids[1..] {
            assert!(store.get(*id).is_some());
        }
        assert_eq!(PROBE_KEEP, 4);
    }

    fn rgba_of(png: &[u8]) -> ClipImage {
        let d = glance_imaging::decode_rgba(png, 1 << 26).unwrap();
        ClipImage {
            width: d.width,
            height: d.height,
            rgba: d.rgba,
        }
    }

    #[test]
    fn clipboard_bitmap_probe_and_empty() {
        let store = ProbeStore::default();
        let mut clip = FakeClip {
            files: None,
            image: Ok(Some(rgba_of(&base_png()))),
        };
        let ok = probe_clipboard(&store, &mut clip, Decoder::SYSTEM).unwrap();
        assert_eq!(ok.label, "");
        assert_eq!(ok.kind, ProbeKind::Clipboard);
        assert!(store.get(ok.probe).is_some());

        let mut empty = FakeClip {
            files: None,
            image: Ok(None),
        };
        assert_eq!(
            probe_clipboard(&store, &mut empty, Decoder::SYSTEM).unwrap_err(),
            ProbeError::Empty
        );
        let mut bad = FakeClip {
            files: None,
            image: Err(Unreadable),
        };
        assert_eq!(
            probe_clipboard(&store, &mut bad, Decoder::SYSTEM).unwrap_err(),
            ProbeError::Unreadable
        );
    }

    #[test]
    fn clipboard_files_use_the_first_image_file() {
        let d = tempfile::tempdir().unwrap();
        let txt = d.path().join("n.txt");
        std::fs::write(&txt, b"x").unwrap();
        let png = d.path().join("pic.png");
        std::fs::write(&png, base_png()).unwrap();
        let store = ProbeStore::default();
        let mut clip = FakeClip {
            files: Some(vec![txt.clone(), png]),
            image: Ok(None),
        };
        let ok = probe_clipboard(&store, &mut clip, Decoder::SYSTEM).unwrap();
        assert_eq!(ok.label, "pic.png");
        let mut only_txt = FakeClip {
            files: Some(vec![txt]),
            image: Ok(None),
        };
        assert_eq!(
            probe_clipboard(&store, &mut only_txt, Decoder::SYSTEM).unwrap_err(),
            ProbeError::NotImage
        );
    }

    #[test]
    fn big_clipboard_bitmap_is_shrunk_before_features() {
        let store = ProbeStore::default();
        let png = color_blocks(
            1200,
            800,
            &[([200, 20, 20, 255], 0.5), ([20, 20, 200, 255], 0.5)],
        );
        let mut clip = FakeClip {
            files: None,
            image: Ok(Some(rgba_of(&png))),
        };
        let ok = probe_clipboard(&store, &mut clip, Decoder::SYSTEM).unwrap();
        let f = store.get(ok.probe).unwrap();
        assert!((f.aspect - 1.5).abs() < 0.02);
    }

    #[test]
    fn pick_reads_the_pixel_from_a_decoded_small_image() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("red.png");
        std::fs::write(&p, color_blocks(40, 20, &[([255, 0, 0, 255], 1.0)])).unwrap();
        let (_cd, c) = cache();
        for (x, y) in [(0.0, 0.0), (0.5, 0.5), (1.0, 1.0), (7.0, -3.0)] {
            let hex = pick_at(&p, &c, Decoder::SYSTEM, x, y).unwrap();
            let rgb = u32::from_str_radix(&hex[1..], 16).unwrap();
            let (r, g, b) = (
                (rgb >> 16) as i32,
                (rgb >> 8 & 255) as i32,
                (rgb & 255) as i32,
            );
            assert!(r >= 253 && g <= 2 && b <= 2, "({x},{y}) {hex}");
        }
        assert_eq!(
            pick_at(&d.path().join("no.png"), &c, Decoder::SYSTEM, 0.5, 0.5),
            None
        );
    }

    #[test]
    fn pick_prefers_the_cached_thumbnail() {
        use crate::thumbs::Tier;
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("g.png");
        // 磁盘上是红的，缓存里放一张绿的：取到绿的说明读了缓存。
        std::fs::write(&p, color_blocks(40, 20, &[([255, 0, 0, 255], 1.0)])).unwrap();
        let (_cd, c) = cache();
        let green = color_blocks(40, 20, &[([0, 255, 0, 255], 1.0)]);
        let webp = Decoder::SYSTEM.thumbnail(&green, 320).unwrap().webp;
        let key = ThumbCache::key_for_file(&p, Tier::S).unwrap();
        c.put(&key, &webp).unwrap();
        let hex = pick_at(&p, &c, Decoder::SYSTEM, 0.5, 0.5).unwrap();
        let rgb = u32::from_str_radix(&hex[1..], 16).unwrap();
        let (r, g, b) = (
            (rgb >> 16) as i32,
            (rgb >> 8 & 255) as i32,
            (rgb & 255) as i32,
        );
        assert!(r <= 3 && g >= 252 && b <= 3, "{hex}");
    }

    #[test]
    fn pick_of_a_transparent_point_is_none() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("t.png");
        std::fs::write(&p, color_blocks(16, 16, &[([0, 0, 0, 0], 1.0)])).unwrap();
        let (_cd, c) = cache();
        assert_eq!(pick_at(&p, &c, Decoder::SYSTEM, 0.5, 0.5), None);
    }

    fn rec(rel: &str, fmt: Fmt, camera: u16) -> Rec {
        let mut r = Rec::listed(rel, 1, 1);
        r.fmt = Some(fmt);
        r.camera = camera;
        r
    }

    #[test]
    fn facets_count_within_scope_only() {
        use crate::search::mirror::AnnotLite;
        let mut ix = Index::new(PathBuf::from("/r"), RootKind::Lib { uid: "U".into() });
        ix.cameras = vec!["Canon EOS R5".into(), "iPhone 15".into()];
        ix.upsert(rec("a/1.jpg", Fmt::Jpeg, 1));
        ix.upsert(rec("a/2.jpg", Fmt::Jpeg, 1));
        ix.upsert(rec("a/3.png", Fmt::Png, 2));
        ix.upsert(rec("b/4.png", Fmt::Png, 0));
        let a = |u: &str| AnnotLite {
            source_page: Some(u.to_string()),
            ..Default::default()
        };
        ix.set_annot("a/1.jpg", a("https://Pinterest.com/x"));
        ix.set_annot("a/3.png", a("https://pinterest.com/y"));
        ix.set_annot("b/4.png", a("https://unsplash.com/z"));

        let mut acc = FacetAcc::default();
        acc.add(&ix, Some("a"), &[], false);
        let f = acc.finish();
        let fmts: Vec<(&str, u32)> = f
            .formats
            .iter()
            .map(|x| (x.key.as_str(), x.count))
            .collect();
        assert_eq!(fmts, [("jpeg", 2), ("png", 1)]);
        let cams: Vec<(&str, u32)> = f
            .cameras
            .iter()
            .map(|x| (x.name.as_str(), x.count))
            .collect();
        assert_eq!(cams, [("Canon EOS R5", 2), ("iPhone 15", 1)]);
        let doms: Vec<(&str, u32)> = f
            .domains
            .iter()
            .map(|x| (x.name.as_str(), x.count))
            .collect();
        assert_eq!(doms, [("pinterest.com", 2)]);

        let mut acc = FacetAcc::default();
        acc.add(&ix, None, &["a".to_string()], false);
        let f = acc.finish();
        assert_eq!(f.formats.len(), 1);
        assert_eq!(f.domains[0].name, "unsplash.com");
        assert!(f.cameras.is_empty());
    }

    #[test]
    fn features_json_hex_and_share() {
        let mut r = Rec::listed("x.png", 1, 1);
        r.stage = crate::search::model::Stage::Featured;
        r.colors = vec![(
            glance_imaging::pack_lab(glance_imaging::srgb_to_oklab([255, 0, 0])),
            128,
        )];
        r.alpha_share = 51;
        let f = features_of(&r).unwrap();
        assert_eq!(f.colors.len(), 1);
        let hex = &f.colors[0].hex;
        assert!(hex.starts_with('#') && hex.len() == 7);
        assert!((f.colors[0].share - 128.0 / 255.0).abs() < 1e-6);
        assert!((f.alpha_share - 0.2).abs() < 1e-6);
        r.stage = crate::search::model::Stage::Meta;
        assert!(features_of(&r).is_none());
    }
}
