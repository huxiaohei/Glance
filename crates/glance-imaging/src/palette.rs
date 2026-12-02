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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::oklab::*;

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
        assert!(!p.swatches.is_empty() && p.swatches.len() <= 6);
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
}
