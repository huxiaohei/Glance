//! 主色提取：缩小、减色、按 OKLab 合并相近色，得到至多 6 个主色与透明占比。

use crate::encode::RgbaView;
use crate::oklab::{Lab, delta_e, srgb_to_oklab};
use crate::quantize::quantize;

/// 先把长边缩到不超过这个值再减色。
const MAX_EDGE: u32 = 128;
/// 主色个数上限。
const MAX_SWATCHES: usize = 6;
/// 两个主色的最小色差，更近的合并。
const MIN_DELTA_E: f32 = 0.04;
/// 占比低于它的主色丢掉。
const MIN_SHARE: f32 = 0.01;
/// 透明度低于它算透明。
const ALPHA_CUT: u8 = 128;

// ---- 颜色条件的阈值（设计 7.2；起点值，用 `colors` 校准样张定型）----
/// 精确色：色差上限 `T = BASE + SLOPE·c`。
const EXACT_DE_BASE: f32 = 0.05;
const EXACT_DE_SLOPE: f32 = 0.13;
/// 目标彩度达到它才加色相护栏。
const EXACT_CHROMATIC_MIN: f32 = 0.05;
/// 色相护栏：`|Δh| ≤ BASE + SLOPE·c`（度）。
const EXACT_HUE_BASE: f32 = 15.0;
const EXACT_HUE_SLOPE: f32 = 35.0;
/// 彩度护栏：`Cp ≥ (BASE − SLOPE·c)·Cq`。
const EXACT_CHROMA_BASE: f32 = 0.7;
const EXACT_CHROMA_SLOPE: f32 = 0.3;
/// 预设色系：彩色八格共用的彩度下限与亮度范围。
const HUE_C_MIN: f32 = 0.06;
const HUE_L_MIN: f32 = 0.3;
const HUE_L_MAX: f32 = 0.95;
/// 接近程度把色相区间两端各放宽 `HUE_WIDEN·c` 度。
const HUE_WIDEN: f32 = 15.0;
/// 彩色八格的色相区间 [起, 止)（度），顺序同 `Preset` 的前八项；玫红跨 0°。
const HUE_BANDS: [(f32, f32); 8] = [
    (10.0, 40.0),
    (40.0, 70.0),
    (70.0, 110.0),
    (110.0, 170.0),
    (170.0, 225.0),
    (225.0, 280.0),
    (280.0, 330.0),
    (330.0, 10.0),
];
const BROWN_HUE: (f32, f32) = (30.0, 80.0);
const BROWN_C: (f32, f32) = (0.04, 0.14);
const BROWN_L: (f32, f32) = (0.25, 0.6);
const BEIGE_HUE: (f32, f32) = (60.0, 110.0);
const BEIGE_C: (f32, f32) = (0.02, 0.08);
const BEIGE_L_MIN: f32 = 0.85;
const BLACK_L_MAX: f32 = 0.22;
const WHITE_L_MIN: f32 = 0.93;
const NEUTRAL_C_MAX: f32 = 0.03;
/// 低饱和：按占比加权的平均彩度低于它。
const LOW_SAT_MEAN_C: f32 = 0.04;
/// 鲜艳：彩度不低于 `VIVID_C` 的主色占比之和不低于 `VIVID_SHARE`。
const VIVID_C: f32 = 0.15;
const VIVID_SHARE: f32 = 0.30;

#[derive(Clone, Copy, Debug)]
pub struct Swatch {
    pub lab: Lab,
    /// 占不透明像素的比例。
    pub share: f32,
}

#[derive(Clone, Debug)]
pub struct Palette {
    /// 至多 6 个，按占比降序。
    pub swatches: Vec<Swatch>,
    /// 透明像素（透明度 < 128）占全部像素的比例。
    pub alpha_share: f32,
}

/// 面积平均缩小到长边 ≤ MAX_EDGE，按透明度加权，输出不预乘的 RGBA。
fn shrink(img: &RgbaView) -> (u32, u32, Vec<u8>) {
    let (w, h) = (img.width as usize, img.height as usize);
    let long = w.max(h);
    if long <= MAX_EDGE as usize {
        return (img.width, img.height, img.data.to_vec());
    }
    let f = |v: usize| (v * MAX_EDGE as usize + long / 2) / long;
    let (tw, th) = (f(w).max(1), f(h).max(1));
    let mut out = Vec::with_capacity(tw * th * 4);
    for ty in 0..th {
        let (y0, y1) = (ty * h / th, ((ty + 1) * h / th).max(ty * h / th + 1));
        for tx in 0..tw {
            let (x0, x1) = (tx * w / tw, ((tx + 1) * w / tw).max(tx * w / tw + 1));
            let (mut r, mut g, mut b, mut a, mut n) = (0u64, 0u64, 0u64, 0u64, 0u64);
            for y in y0..y1 {
                for x in x0..x1 {
                    let p = &img.data[(y * w + x) * 4..][..4];
                    let pa = u64::from(p[3]);
                    r += u64::from(p[0]) * pa;
                    g += u64::from(p[1]) * pa;
                    b += u64::from(p[2]) * pa;
                    a += pa;
                    n += 1;
                }
            }
            match (r + a / 2).checked_div(a) {
                None => out.extend_from_slice(&[0, 0, 0, 0]),
                Some(rr) => out.extend_from_slice(&[
                    rr as u8,
                    ((g + a / 2) / a) as u8,
                    ((b + a / 2) / a) as u8,
                    ((a + n / 2) / n) as u8,
                ]),
            }
        }
    }
    (tw as u32, th as u32, out)
}

pub fn dominant_colors(img: RgbaView) -> Palette {
    let empty = Palette {
        swatches: Vec::new(),
        alpha_share: 0.0,
    };
    let expected = (img.width as usize)
        .checked_mul(img.height as usize)
        .and_then(|p| p.checked_mul(4));
    if img.width == 0 || img.height == 0 || expected != Some(img.data.len()) {
        return empty;
    }
    let (w, h, mut data) = shrink(&img);
    // 透明度二值化：透明的变成全透明，其余变成不透明，减色就不会产生半透明项
    let mut clear = vec![false; (w * h) as usize];
    for (px, c) in data.chunks_exact_mut(4).zip(clear.iter_mut()) {
        if px[3] < ALPHA_CUT {
            px.copy_from_slice(&[0, 0, 0, 0]);
            *c = true;
        } else {
            px[3] = 255;
        }
    }
    let total = clear.len();
    let transparent = clear.iter().filter(|c| **c).count();
    let opaque = total - transparent;
    let alpha_share = transparent as f32 / total as f32;
    if opaque == 0 {
        return Palette {
            swatches: Vec::new(),
            alpha_share,
        };
    }

    let (pal, idx) = quantize(
        RgbaView {
            width: w,
            height: h,
            data: &data,
        },
        16,
        10,
    );
    let mut counts = vec![0usize; pal.len()];
    for (i, c) in idx.iter().zip(&clear) {
        if !*c {
            counts[usize::from(*i)] += 1;
        }
    }
    let mut sw: Vec<(Lab, f32)> = pal
        .iter()
        .zip(&counts)
        .filter(|(_, n)| **n > 0)
        .map(|(p, n)| (srgb_to_oklab([p[0], p[1], p[2]]), *n as f32 / opaque as f32))
        .collect();

    // 反复合并色差最小的一对，直到个数与间距都达标
    while sw.len() > 1 {
        let mut best = (0, 1, f32::MAX);
        for i in 0..sw.len() {
            for j in i + 1..sw.len() {
                let d = delta_e(sw[i].0, sw[j].0);
                if d < best.2 {
                    best = (i, j, d);
                }
            }
        }
        if sw.len() <= MAX_SWATCHES && best.2 >= MIN_DELTA_E {
            break;
        }
        let (i, j, _) = best;
        let ((a, sa), (b, sb)) = (sw[i], sw[j]);
        let s = sa + sb;
        sw[i] = (
            Lab {
                l: (a.l * sa + b.l * sb) / s,
                a: (a.a * sa + b.a * sb) / s,
                b: (a.b * sa + b.b * sb) / s,
            },
            s,
        );
        sw.remove(j);
    }
    sw.retain(|(_, s)| *s >= MIN_SHARE);
    sw.sort_by(|x, y| y.1.total_cmp(&x.1));
    Palette {
        swatches: sw
            .into_iter()
            .map(|(lab, share)| Swatch { lab, share })
            .collect(),
        alpha_share,
    }
}

/// 16 格预设，serde 名与草图顺序一致。
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Preset {
    Red,
    Orange,
    Yellow,
    Green,
    Cyan,
    Blue,
    Purple,
    Rose,
    Brown,
    Beige,
    White,
    Gray,
    Black,
    LowSat,
    Vivid,
    Alpha,
}

#[derive(Clone, Copy, Debug)]
pub enum ColorTarget {
    Exact(Lab),
    Preset(Preset),
}

/// 色相 h 是否落在 [lo, hi)（可跨 0°），两端各放宽 `widen` 度。
fn in_hue_band(h: f32, (lo, hi): (f32, f32), widen: f32) -> bool {
    let span = (hi - lo).rem_euclid(360.0) + 2.0 * widen;
    span >= 360.0 || (h - (lo - widen)).rem_euclid(360.0) < span
}

fn hue_diff(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

fn exact_close(p: Lab, q: Lab, c: f32) -> bool {
    if delta_e(p, q) > EXACT_DE_BASE + EXACT_DE_SLOPE * c {
        return false;
    }
    let cq = q.chroma();
    if cq < EXACT_CHROMATIC_MIN {
        return true;
    }
    hue_diff(p.hue_deg(), q.hue_deg()) <= EXACT_HUE_BASE + EXACT_HUE_SLOPE * c
        && p.chroma() >= (EXACT_CHROMA_BASE - EXACT_CHROMA_SLOPE * c) * cq
}

/// 单个主色是否属于某个色系格（只用于八个彩色格、棕、米、黑、白、灰）。
fn in_preset(p: Lab, preset: Preset, c: f32) -> bool {
    let (l, ch, h) = (p.l, p.chroma(), p.hue_deg());
    let widen = HUE_WIDEN * c;
    let idx = preset as usize;
    match preset {
        Preset::Red
        | Preset::Orange
        | Preset::Yellow
        | Preset::Green
        | Preset::Cyan
        | Preset::Blue
        | Preset::Purple
        | Preset::Rose => {
            ch >= HUE_C_MIN
                && (HUE_L_MIN..=HUE_L_MAX).contains(&l)
                && in_hue_band(h, HUE_BANDS[idx], widen)
        }
        Preset::Brown => {
            (BROWN_C.0..BROWN_C.1).contains(&ch)
                && (BROWN_L.0..BROWN_L.1).contains(&l)
                && in_hue_band(h, BROWN_HUE, widen)
        }
        Preset::Beige => {
            (BEIGE_C.0..BEIGE_C.1).contains(&ch)
                && l >= BEIGE_L_MIN
                && in_hue_band(h, BEIGE_HUE, widen)
        }
        Preset::Black => l < BLACK_L_MAX,
        Preset::White => l >= WHITE_L_MIN && ch < NEUTRAL_C_MAX,
        Preset::Gray => ch < NEUTRAL_C_MAX && (BLACK_L_MAX..WHITE_L_MIN).contains(&l),
        Preset::LowSat | Preset::Vivid | Preset::Alpha => false,
    }
}

fn low_sat(p: &Palette) -> bool {
    let total: f32 = p.swatches.iter().map(|s| s.share).sum();
    total > 0.0
        && p.swatches
            .iter()
            .map(|s| s.lab.chroma() * s.share)
            .sum::<f32>()
            / total
            < LOW_SAT_MEAN_C
}

/// 命中的占比之和；低饱和是整图属性，命中记 1，不中记 0。
pub fn color_score(p: &Palette, t: &ColorTarget, closeness: f32) -> f32 {
    let c = closeness.clamp(0.0, 1.0);
    let sum = |f: &dyn Fn(Lab) -> bool| -> f32 {
        p.swatches
            .iter()
            .filter(|s| f(s.lab))
            .map(|s| s.share)
            .sum()
    };
    match t {
        ColorTarget::Exact(q) => sum(&|l| exact_close(l, *q, c)),
        ColorTarget::Preset(Preset::Alpha) => p.alpha_share,
        ColorTarget::Preset(Preset::LowSat) => f32::from(u8::from(low_sat(p))),
        ColorTarget::Preset(Preset::Vivid) => sum(&|l| l.chroma() >= VIVID_C),
        ColorTarget::Preset(pr) => sum(&|l| in_preset(l, *pr, c)),
    }
}

/// 是否满足一个颜色条件；低饱和与鲜艳是整图属性，不看 `min_share`（鲜艳用固定的 30%）。
pub fn color_matches(p: &Palette, t: &ColorTarget, closeness: f32, min_share: f32) -> bool {
    let score = color_score(p, t, closeness);
    match t {
        ColorTarget::Preset(Preset::LowSat) => score > 0.5,
        ColorTarget::Preset(Preset::Vivid) => score >= VIVID_SHARE,
        _ => score > 0.0 && score >= min_share,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::oklab::*;
    use crate::testkit::color_blocks_rgba;

    fn flat(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
        let mut v = Vec::new();
        for y in 0..h {
            for x in 0..w {
                v.extend_from_slice(&f(x, y));
            }
        }
        v
    }

    #[test]
    fn oklab_white_black() {
        let w = srgb_to_oklab([255, 255, 255]);
        assert!((w.l - 1.0).abs() < 1e-3 && w.chroma() < 1e-3);
        assert!(srgb_to_oklab([0, 0, 0]).l < 1e-3);
    }

    #[test]
    fn hue_in_range() {
        for c in [[224, 69, 123], [30, 60, 160], [0, 200, 0], [128, 128, 128]] {
            let h = srgb_to_oklab(c).hue_deg();
            assert!((0.0..360.0).contains(&h));
        }
    }

    #[test]
    fn roundtrip_rgb() {
        for c in [[224, 69, 123], [30, 60, 160], [128, 128, 128]] {
            let back = oklab_to_srgb(srgb_to_oklab(c));
            assert!(
                c.iter()
                    .zip(back)
                    .all(|(a, b)| (*a as i32 - b as i32).abs() <= 1)
            );
        }
    }

    #[test]
    fn two_flat_regions_give_two_swatches() {
        let d = flat(100, 10, |x, _| {
            if x < 70 {
                [0xE0, 0x45, 0x7B, 255]
            } else {
                [128, 128, 128, 255]
            }
        });
        let p = dominant_colors(RgbaView {
            width: 100,
            height: 10,
            data: &d,
        });
        assert_eq!(p.swatches.len(), 2);
        assert!((p.swatches[0].share - 0.7).abs() < 0.02);
        assert!(p.alpha_share < 1e-6);
    }

    #[test]
    fn gradient_capped_at_six() {
        let d = flat(256, 4, |x, _| {
            let h = x as f32 / 256.0 * 6.0;
            let f = h.fract();
            let (r, g, b) = match h as u32 {
                0 => (1.0, f, 0.0),
                1 => (1.0 - f, 1.0, 0.0),
                2 => (0.0, 1.0, f),
                3 => (0.0, 1.0 - f, 1.0),
                4 => (f, 0.0, 1.0),
                _ => (1.0, 0.0, 1.0 - f),
            };
            [(r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8, 255]
        });
        let p = dominant_colors(RgbaView {
            width: 256,
            height: 4,
            data: &d,
        });
        assert!((3..=6).contains(&p.swatches.len()));
        for i in 0..p.swatches.len() {
            for j in i + 1..p.swatches.len() {
                assert!(delta_e(p.swatches[i].lab, p.swatches[j].lab) >= 0.04);
            }
        }
    }

    #[test]
    fn transparent_excluded() {
        let d = flat(20, 10, |x, _| {
            if x < 10 {
                [0, 0, 0, 0]
            } else {
                [20, 40, 220, 255]
            }
        });
        let p = dominant_colors(RgbaView {
            width: 20,
            height: 10,
            data: &d,
        });
        assert!((p.alpha_share - 0.5).abs() < 0.02);
        assert_eq!(p.swatches.len(), 1);
        assert!((p.swatches[0].share - 1.0).abs() < 0.02);
    }

    #[test]
    fn large_image_is_shrunk() {
        let d = flat(400, 300, |x, _| {
            if x < 200 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            }
        });
        let p = dominant_colors(RgbaView {
            width: 400,
            height: 300,
            data: &d,
        });
        assert_eq!(p.swatches.len(), 2);
        assert!((p.swatches[0].share - 0.5).abs() < 0.05);
    }

    #[test]
    fn degenerate_inputs() {
        assert!(
            dominant_colors(RgbaView {
                width: 0,
                height: 0,
                data: &[]
            })
            .swatches
            .is_empty()
        );
        let d = flat(4, 4, |_, _| [9, 9, 9, 0]);
        let p = dominant_colors(RgbaView {
            width: 4,
            height: 4,
            data: &d,
        });
        assert!(p.swatches.is_empty() && (p.alpha_share - 1.0).abs() < 1e-6);
    }

    #[test]
    fn pack_roundtrip_within_quantization() {
        for c in [[224, 69, 123], [0, 255, 0], [255, 255, 255], [0, 0, 255]] {
            let l = srgb_to_oklab(c);
            assert!(delta_e(l, unpack_lab(pack_lab(l))) < 0.01);
        }
    }

    const ROSE: [u8; 4] = [0xE0, 0x45, 0x7B, 255];
    const GRAY: [u8; 4] = [128, 128, 128, 255];
    const RED: [u8; 4] = [220, 40, 30, 255];
    const PURE_RED: [u8; 4] = [255, 0, 0, 255];
    const NAVY: [u8; 4] = [25, 45, 110, 255];
    const DARK_GRAY: [u8; 4] = [60, 60, 60, 255];

    fn pal(blocks: &[([u8; 4], f32)]) -> Palette {
        let d = color_blocks_rgba(200, 10, blocks);
        dominant_colors(RgbaView {
            width: 200,
            height: 10,
            data: &d,
        })
    }

    fn hit(blocks: &[([u8; 4], f32)], p: Preset, c: f32, s: f32) -> bool {
        color_matches(&pal(blocks), &ColorTarget::Preset(p), c, s)
    }

    #[test]
    fn rose_40_matches_rose_preset() {
        assert!(hit(&[(ROSE, 0.4), (GRAY, 0.6)], Preset::Rose, 0.5, 0.10));
    }

    #[test]
    fn gray_with_3pct_red_does_not_match_red() {
        assert!(!hit(&[(GRAY, 0.97), (RED, 0.03)], Preset::Red, 0.5, 0.10));
    }

    #[test]
    fn navy_near_deep_blue_not_dark_gray() {
        let q = ColorTarget::Exact(srgb_to_oklab([30, 60, 160]));
        assert!(color_matches(&pal(&[(NAVY, 1.0)]), &q, 0.5, 0.10));
        assert!(!color_matches(&pal(&[(DARK_GRAY, 1.0)]), &q, 1.0, 0.10));
    }

    #[test]
    fn low_sat_and_vivid_are_whole_image() {
        assert!(hit(&[(GRAY, 1.0)], Preset::LowSat, 0.5, 0.8));
        assert!(!hit(&[(ROSE, 1.0)], Preset::LowSat, 0.5, 0.01));
        assert!(hit(
            &[(PURE_RED, 0.35), (GRAY, 0.65)],
            Preset::Vivid,
            0.5,
            0.8
        ));
        assert!(!hit(
            &[(PURE_RED, 0.2), (GRAY, 0.8)],
            Preset::Vivid,
            0.5,
            0.01
        ));
    }

    #[test]
    fn alpha_uses_min_share() {
        let p = pal(&[([0, 0, 0, 0], 0.2), (GRAY, 0.8)]);
        let t = ColorTarget::Preset(Preset::Alpha);
        assert!(color_matches(&p, &t, 0.5, 0.1));
        assert!(!color_matches(&p, &t, 0.5, 0.3));
    }

    #[test]
    fn black_white_gray_bands() {
        let c = |v: u8| [v, v, v, 255];
        // 亮度边界：L(15)≈0.2 黑，L(40)≈0.33 不是黑；L(245)≈0.97 白，L(225)≈0.91 灰
        assert!(hit(&[(c(15), 1.0)], Preset::Black, 0.5, 0.5));
        assert!(!hit(&[(c(40), 1.0)], Preset::Black, 0.5, 0.5));
        assert!(hit(&[(c(40), 1.0)], Preset::Gray, 0.5, 0.5));
        assert!(!hit(&[(c(15), 1.0)], Preset::Gray, 0.5, 0.5));
        assert!(hit(&[(c(245), 1.0)], Preset::White, 0.5, 0.5));
        assert!(!hit(&[(c(225), 1.0)], Preset::White, 0.5, 0.5));
        assert!(hit(&[(c(225), 1.0)], Preset::Gray, 0.5, 0.5));
        // 彩度边界：略带红的灰（C 超过 0.03）不算灰
        assert!(!hit(&[([150, 120, 120, 255], 1.0)], Preset::Gray, 0.5, 0.5));
    }

    #[test]
    fn closeness_widens_hue() {
        // 目标蓝，图里是偏紫约 40° 的蓝
        let q = ColorTarget::Exact(srgb_to_oklab([30, 60, 200]));
        let shifted = srgb_to_oklab([30, 60, 200]);
        let h0 = shifted.hue_deg().to_radians() + 40f32.to_radians();
        let c = shifted.chroma();
        let rgb = oklab_to_srgb(Lab {
            l: shifted.l,
            a: c * h0.cos(),
            b: c * h0.sin(),
        });
        let p = pal(&[([rgb[0], rgb[1], rgb[2], 255], 1.0)]);
        assert!(!color_matches(&p, &q, 0.0, 0.5));
        assert!(color_matches(&p, &q, 1.0, 0.5));
    }

    #[test]
    fn closeness_widens_preset_hue_band() {
        // 蓝的色相区间从 225° 起；218° 的颜色（青蓝之间）接近程度 0 时不算蓝，1 时放宽 15° 后算
        let h = 218f32.to_radians();
        let lab = Lab {
            l: 0.55,
            a: 0.12 * h.cos(),
            b: 0.12 * h.sin(),
        };
        assert!((lab.hue_deg() - 218.0).abs() < 0.01);
        let p = Palette {
            swatches: vec![Swatch { lab, share: 1.0 }],
            alpha_share: 0.0,
        };
        let t = ColorTarget::Preset(Preset::Blue);
        assert!(!color_matches(&p, &t, 0.0, 0.5));
        assert!(color_matches(&p, &t, 1.0, 0.5));
    }

    #[test]
    fn near_identical_regions_collapse() {
        // ΔE < 0.04 的两块合成一个主色
        let p = pal(&[([128, 128, 128, 255], 0.5), ([131, 128, 128, 255], 0.5)]);
        assert_eq!(p.swatches.len(), 1);
    }

    #[test]
    fn half_percent_speck_dropped() {
        let p = pal(&[(GRAY, 0.5), (NAVY, 0.495), (RED, 0.005)]);
        assert_eq!(p.swatches.len(), 2);
    }

    #[test]
    fn alpha_127_transparent_128_opaque() {
        let a = pal(&[([200, 30, 30, 127], 1.0)]);
        assert!(a.swatches.is_empty() && (a.alpha_share - 1.0).abs() < 1e-6);
        let b = pal(&[([200, 30, 30, 128], 1.0)]);
        assert_eq!(b.swatches.len(), 1);
        assert!(b.alpha_share < 1e-6);
    }

    #[test]
    fn swatches_descending_share() {
        let p = pal(&[(GRAY, 0.2), (NAVY, 0.5), (RED, 0.3)]);
        assert_eq!(p.swatches.len(), 3);
        assert!(p.swatches.windows(2).all(|w| w[0].share >= w[1].share));
    }
}
