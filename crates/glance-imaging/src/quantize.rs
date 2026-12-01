//! 减色：把 RGBA 图量化成不超过 colors 个颜色的调色板与逐像素索引。
//! 封装在一个函数后面，日后换库只改这里。

use std::collections::HashMap;

use crate::encode::RgbaView;

/// 参与选色的不同颜色超过这个数时，先把相近的颜色并成一桶再选色（只影响选色，最后的映射仍逐色精确）。
const TRAIN_MAX: usize = 131_072;

/// 减色，支持透明通道。返回（调色板 RGBA，逐像素索引）。
/// colors 夹到 8..=256；sample 是速度因子（1 最慢最准，30 最快），夹到 1..=30，决定迭代优化的轮数。
/// 不同颜色数不超过 colors 时调色板就是原色（精确）。否则在“预乘透明度”的颜色空间里选色：
/// 先中位切分（每次切误差最大的那一盒），再对全部颜色做几轮 k-means 修正。
/// 预乘之后，透明度差一点（250 与 255）的同色离得很近，几乎看不见的淡边（alpha 很小）也离全透明很近，
/// 所以调色板位按“误差”而不是按像素数分配，少量鲜明的颜色不会被平均掉，淡边也不会被抬亮。
/// 硬性规则：全透明像素一律落到第 0 项 [0,0,0,0]；不透明像素只用不透明的调色板项，
/// 半透明像素只用半透明的项（不透明的图不会因减色带上透明度，反之亦然）。
/// 算法无随机数，同输入同参数结果相同。
pub fn quantize(img: RgbaView, colors: u16, sample: i32) -> (Vec<[u8; 4]>, Vec<u8>) {
    let colors = usize::from(colors.clamp(8, 256));
    if let Some(exact) = exact_palette(img.data, colors) {
        return exact;
    }
    let rounds = ((31 - sample.clamp(1, 30)) / 4).clamp(1, 8) as usize;

    // 不同颜色及像素数（全透明的不算），按颜色排序保证结果确定
    let mut hist: HashMap<u32, u32> = HashMap::new();
    let mut has_clear = false;
    for px in img.data.chunks_exact(4) {
        if px[3] == 0 {
            has_clear = true;
            continue;
        }
        *hist
            .entry(u32::from_be_bytes([px[0], px[1], px[2], px[3]]))
            .or_insert(0) += 1;
    }
    let mut uniq: Vec<(u32, u32)> = hist.into_iter().collect();
    uniq.sort_unstable_by_key(|&(k, _)| k);

    let train = training_set(&uniq);
    let budget = colors - usize::from(has_clear);
    let mut centers = median_cut(&train, budget);
    lloyd(&train, &mut centers, rounds);

    // 定稿：中心换回不预乘的 RGBA；映射用定稿后的颜色重新预乘，与解码结果一致
    let mut palette: Vec<[u8; 4]> = Vec::with_capacity(colors);
    if has_clear {
        palette.push([0, 0, 0, 0]);
    }
    for c in &centers {
        palette.push(unpremultiply(c));
    }
    let final_pts: Vec<Center> = palette
        .iter()
        .enumerate()
        .skip(usize::from(has_clear))
        .map(|(i, p)| Center {
            p: premultiply(*p),
            opaque: p[3] == 255,
            index: i as u8,
        })
        .collect();
    let mut lut: HashMap<u32, u8> = HashMap::with_capacity(uniq.len());
    for &(k, _) in &uniq {
        let rgba = k.to_be_bytes();
        let pt = premultiply(rgba);
        let best = nearest(&final_pts, &pt, rgba[3] == 255);
        lut.insert(k, final_pts[best].index);
    }
    let indices = img
        .data
        .chunks_exact(4)
        .map(|px| {
            if px[3] == 0 {
                0
            } else {
                lut[&u32::from_be_bytes([px[0], px[1], px[2], px[3]])]
            }
        })
        .collect();
    (palette, indices)
}

/// acc += p × w，逐通道。
fn add_weighted(acc: &mut [f64; 4], p: &[f32; 4], w: f64) {
    for (a, &v) in acc.iter_mut().zip(p) {
        *a += f64::from(v) * w;
    }
}

/// 选色用的点：预乘后的 RGBA、权重（像素数）、是否不透明。
struct Point {
    p: [f32; 4],
    w: f32,
    opaque: bool,
}

/// 调色板候选：预乘后的 RGBA、是否不透明、在调色板里的位置（定稿后才有意义）。
struct Center {
    p: [f32; 4],
    opaque: bool,
    index: u8,
}

fn premultiply([r, g, b, a]: [u8; 4]) -> [f32; 4] {
    let f = f32::from(a) / 255.0;
    [
        f32::from(r) * f,
        f32::from(g) * f,
        f32::from(b) * f,
        f32::from(a),
    ]
}

fn unpremultiply(c: &Center) -> [u8; 4] {
    let a = if c.opaque {
        255.0
    } else {
        c.p[3].round().clamp(1.0, 254.0)
    };
    let ch = |v: f32| (v * 255.0 / a).round().clamp(0.0, 255.0) as u8;
    [ch(c.p[0]), ch(c.p[1]), ch(c.p[2]), a as u8]
}

fn dist(a: &[f32; 4], b: &[f32; 4]) -> f32 {
    (0..4).map(|i| (a[i] - b[i]) * (a[i] - b[i])).sum()
}

/// 同一类（不透明 / 半透明）里最近的中心。调用方保证这一类至少有一个中心。
fn nearest(centers: &[Center], p: &[f32; 4], opaque: bool) -> usize {
    let mut best = usize::MAX;
    let mut best_d = f32::INFINITY;
    for (i, c) in centers.iter().enumerate() {
        if c.opaque != opaque {
            continue;
        }
        let d = dist(&c.p, p);
        if d < best_d {
            best_d = d;
            best = i;
        }
    }
    best
}

/// 不同颜色不多时逐色参与选色；太多时把每通道低 2 位相同的颜色并成一桶（取加权平均），不透明与否分开并。
fn training_set(uniq: &[(u32, u32)]) -> Vec<Point> {
    let point = |k: u32, n: u32| Point {
        p: premultiply(k.to_be_bytes()),
        w: n as f32,
        opaque: k & 0xff == 0xff,
    };
    if uniq.len() <= TRAIN_MAX {
        return uniq.iter().map(|&(k, n)| point(k, n)).collect();
    }
    let mut buckets: HashMap<u32, ([f64; 4], f64)> = HashMap::new();
    for &(k, n) in uniq {
        let [r, g, b, a] = k.to_be_bytes();
        let key =
            u32::from_be_bytes([r >> 2, g >> 2, b >> 2, if a == 255 { 0xff } else { a >> 2 }]);
        let p = premultiply([r, g, b, a]);
        let e = buckets.entry(key).or_insert(([0.0; 4], 0.0));
        add_weighted(&mut e.0, &p, f64::from(n));
        e.1 += f64::from(n);
    }
    let mut out: Vec<(u32, Point)> = buckets
        .into_iter()
        .map(|(key, (sum, w))| {
            let p = [0, 1, 2, 3].map(|c| (sum[c] / w) as f32);
            (
                key,
                Point {
                    p,
                    w: w as f32,
                    opaque: key & 0xff == 0xff,
                },
            )
        })
        .collect();
    out.sort_unstable_by_key(|&(key, _)| key);
    out.into_iter().map(|(_, p)| p).collect()
}

/// 一盒点：成员、类别、加权误差（到加权均值的平方距离之和）。
struct Bin {
    items: Vec<usize>,
    opaque: bool,
    sse: f64,
}

fn mean_of(pts: &[Point], items: &[usize]) -> [f32; 4] {
    let mut s = [0f64; 4];
    let mut w = 0f64;
    for &i in items {
        add_weighted(&mut s, &pts[i].p, f64::from(pts[i].w));
        w += f64::from(pts[i].w);
    }
    [0, 1, 2, 3].map(|c| (s[c] / w) as f32)
}

fn bin(pts: &[Point], items: Vec<usize>, opaque: bool) -> Bin {
    let m = mean_of(pts, &items);
    let sse = items
        .iter()
        .map(|&i| f64::from(dist(&pts[i].p, &m)) * f64::from(pts[i].w))
        .sum();
    Bin { items, opaque, sse }
}

/// 中位切分：不透明与半透明各起一盒，之后每次把误差最大的盒沿方差最大的轴在加权中位处一分为二，
/// 直到盒数达到 budget 或没有可分的盒。返回各盒的加权均值。
fn median_cut(pts: &[Point], budget: usize) -> Vec<Center> {
    let mut bins: Vec<Bin> = Vec::new();
    for opaque in [true, false] {
        let items: Vec<usize> = (0..pts.len())
            .filter(|&i| pts[i].opaque == opaque)
            .collect();
        if !items.is_empty() {
            bins.push(bin(pts, items, opaque));
        }
    }
    while bins.len() < budget {
        let Some(pick) = (0..bins.len())
            .filter(|&b| bins[b].items.len() >= 2 && bins[b].sse > 0.0)
            .max_by(|&a, &b| bins[a].sse.total_cmp(&bins[b].sse))
        else {
            break;
        };
        let Bin {
            mut items, opaque, ..
        } = bins.swap_remove(pick);
        let m = mean_of(pts, &items);
        let axis = (0..4)
            .max_by(|&a, &b| {
                let var = |c: usize| -> f64 {
                    items
                        .iter()
                        .map(|&i| f64::from((pts[i].p[c] - m[c]).powi(2)) * f64::from(pts[i].w))
                        .sum()
                };
                var(a).total_cmp(&var(b))
            })
            .unwrap_or(0);
        items.sort_by(|&a, &b| pts[a].p[axis].total_cmp(&pts[b].p[axis]).then(a.cmp(&b)));
        let total: f64 = items.iter().map(|&i| f64::from(pts[i].w)).sum();
        let mut acc = 0f64;
        let mut cut = 1;
        for (k, &i) in items.iter().enumerate() {
            acc += f64::from(pts[i].w);
            if acc * 2.0 >= total {
                cut = k + 1;
                break;
            }
        }
        let cut = cut.clamp(1, items.len() - 1);
        let right = items.split_off(cut);
        bins.push(bin(pts, items, opaque));
        bins.push(bin(pts, right, opaque));
    }
    bins.iter()
        .map(|b| Center {
            p: mean_of(pts, &b.items),
            opaque: b.opaque,
            index: 0,
        })
        .collect()
}

/// k-means 修正：每个点归到同类里最近的中心，中心移到成员的加权均值；没有成员的中心不动。
fn lloyd(pts: &[Point], centers: &mut [Center], rounds: usize) {
    for _ in 0..rounds {
        let mut sum = vec![[0f64; 4]; centers.len()];
        let mut w = vec![0f64; centers.len()];
        for pt in pts {
            let k = nearest(centers, &pt.p, pt.opaque);
            add_weighted(&mut sum[k], &pt.p, f64::from(pt.w));
            w[k] += f64::from(pt.w);
        }
        let mut moved = 0f32;
        for (k, c) in centers.iter_mut().enumerate() {
            if w[k] > 0.0 {
                let p = [0, 1, 2, 3].map(|i| (sum[k][i] / w[k]) as f32);
                moved = moved.max(dist(&p, &c.p));
                c.p = p;
            }
        }
        if moved < 0.25 {
            break;
        }
    }
}

/// 图里不同的颜色不超过 colors 个时直接用原色当调色板，一个都不失真
/// （一个都不失真，也省掉选色的时间）。超过则返回 None。
fn exact_palette(data: &[u8], colors: usize) -> Option<(Vec<[u8; 4]>, Vec<u8>)> {
    let mut map: HashMap<[u8; 4], u8> = HashMap::new();
    let mut palette = Vec::new();
    let mut indices = Vec::with_capacity(data.len() / 4);
    for px in data.chunks_exact(4) {
        let key = [px[0], px[1], px[2], px[3]];
        let idx = match map.get(&key) {
            Some(&i) => i,
            None => {
                if palette.len() == colors {
                    return None;
                }
                let i = palette.len() as u8;
                map.insert(key, i);
                palette.push(key);
                i
            }
        };
        indices.push(idx);
    }
    Some((palette, indices))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 平滑渐变（不同颜色远多于 256 种），alpha 统一为 a。
    fn gradient(w: u32, h: u32, a: u8) -> Vec<u8> {
        let mut d = Vec::new();
        for y in 0..h {
            for x in 0..w {
                d.extend_from_slice(&[
                    (x * 255 / w) as u8,
                    (y * 255 / h) as u8,
                    ((x + y) * 127 / (w + h)) as u8,
                    a,
                ]);
            }
        }
        d
    }

    fn run(w: u32, h: u32, d: &[u8], colors: u16) -> Vec<[u8; 4]> {
        let (palette, indices) = quantize(
            RgbaView {
                width: w,
                height: h,
                data: d,
            },
            colors,
            10,
        );
        indices.iter().map(|&i| palette[i as usize]).collect()
    }

    #[test]
    fn rare_opaque_colors_among_mostly_translucent_pixels_are_kept() {
        // 主体是 alpha 250 的大片渐变（AI 出图常见），只有少量真正不透明的像素，各是一种鲜明的颜色
        let (w, h) = (200u32, 100u32);
        let mut d = gradient(w, h, 250);
        let solid: [[u8; 3]; 6] = [
            [255, 0, 0],
            [0, 0, 255],
            [0, 255, 0],
            [255, 255, 0],
            [255, 255, 255],
            [0, 0, 0],
        ];
        for (k, c) in solid.iter().enumerate() {
            for j in 0..20 {
                let i = (k * 20 + j) * 4;
                d[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        let out = run(w, h, &d, 256);
        for (src, o) in d.chunks_exact(4).zip(&out).take(120) {
            assert_eq!(o[3], 255);
            for c in 0..3 {
                assert!(src[c].abs_diff(o[c]) <= 24, "{src:?} -> {o:?}");
            }
        }
    }

    #[test]
    fn faint_halo_stays_faint() {
        // 轮廓外一圈 alpha 很小的淡边：不能被抬成明显可见的点
        let (w, h) = (200u32, 100u32);
        let mut d = gradient(w, h, 255);
        for px in d.chunks_exact_mut(4).take(4000) {
            px[3] = 3;
        }
        let out = run(w, h, &d, 256);
        for o in out.iter().take(4000) {
            assert!(o[3] <= 8, "alpha 3 -> {}", o[3]);
        }
    }

    #[test]
    fn translucent_gradient_error_is_small_at_full_palette() {
        let (w, h) = (256u32, 256u32);
        let d = gradient(w, h, 250);
        let out = run(w, h, &d, 256);
        let mut worst = 0u8;
        for (src, o) in d.chunks_exact(4).zip(&out) {
            for c in 0..4 {
                worst = worst.max(src[c].abs_diff(o[c]));
            }
        }
        assert!(worst <= 12, "最大误差 {worst}");
    }

    #[test]
    fn same_input_same_output() {
        let (w, h) = (128u32, 128u32);
        let mut d = gradient(w, h, 200);
        for px in d.chunks_exact_mut(4).step_by(3) {
            px[3] = 255;
        }
        assert_eq!(run(w, h, &d, 64), run(w, h, &d, 64));
    }

    #[test]
    fn quantize_palette_le_colors() {
        let (w, h) = (64u32, 64u32);
        let mut data = Vec::new();
        for y in 0..h {
            for x in 0..w {
                data.extend_from_slice(&[(x * 4) as u8, (y * 4) as u8, ((x + y) * 2) as u8, 255]);
            }
        }
        let img = RgbaView {
            width: w,
            height: h,
            data: &data,
        };
        let (palette, indices) = quantize(img, 32, 10);
        assert!(palette.len() <= 32 && !palette.is_empty());
        assert_eq!(indices.len(), (w * h) as usize);
        assert!(indices.iter().all(|&i| (i as usize) < palette.len()));
    }

    fn noisy(n: usize) -> Vec<u8> {
        let mut seed = 99u32;
        let mut d = Vec::new();
        for _ in 0..n {
            for _ in 0..3 {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                d.push((seed >> 24) as u8);
            }
            d.push(255);
        }
        d
    }

    #[test]
    fn tiny_image_with_more_colors_than_palette_does_not_panic() {
        let d = noisy(20);
        let (palette, indices) = quantize(
            RgbaView {
                width: 20,
                height: 1,
                data: &d,
            },
            18,
            30,
        );
        assert!(palette.len() <= 18);
        assert_eq!(indices.len(), 20);
        assert!(indices.iter().all(|&i| (i as usize) < palette.len()));
    }

    #[test]
    fn minimal_colors_with_transparency_is_safe() {
        let mut d = noisy(100);
        for px in d.chunks_exact_mut(4).take(30) {
            px[3] = 0;
        }
        for px in d.chunks_exact_mut(4).skip(30).take(30) {
            px[3] = 100;
        }
        for colors in [1u16, 2, 3, 8, 18] {
            let (palette, indices) = quantize(
                RgbaView {
                    width: 100,
                    height: 1,
                    data: &d,
                },
                colors,
                30,
            );
            assert!(palette.len() <= usize::from(colors.max(8)));
            assert!(indices.iter().all(|&i| (i as usize) < palette.len()));
            for (px, &i) in d.chunks_exact(4).zip(&indices) {
                let a = palette[i as usize][3];
                assert!(a.abs_diff(px[3]) <= 24, "alpha {} -> {}", px[3], a);
            }
        }
    }
}
