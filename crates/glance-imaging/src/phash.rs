//! 感知指纹：灰度 → 面积平均 32×32 → 二维 DCT-II → 左上 8×8 去直流的 63 个系数（补一位 0）与中位数比较。
//! 透明像素先按不透明度合成到中灰（128）上再取灰度，所以全透明区域对指纹没有贡献。
//! 输入为空或长度不符时返回 0，不会 panic。

use crate::encode::RgbaView;

const N: usize = 32;
const K: usize = 8;

/// 整幅图的指纹。
pub fn phash(img: RgbaView) -> u64 {
    hash_rect(&img, 0, 0, img.width as usize, img.height as usize)
}

/// 四边各裁 5% 后的指纹。
pub fn phash_center(img: RgbaView) -> u64 {
    let (w, h) = (img.width as usize, img.height as usize);
    let (mx, my) = (w * 5 / 100, h * 5 / 100);
    if w < 2 * mx + 1 || h < 2 * my + 1 {
        return hash_rect(&img, 0, 0, w, h);
    }
    hash_rect(&img, mx, my, w - 2 * mx, h - 2 * my)
}

/// 两个指纹的汉明距离。
pub fn hamming(a: u64, b: u64) -> u32 {
    (a ^ b).count_ones()
}

/// 两张图的距离：（整幅、中间）两两组合取最小。
pub fn pair_distance(a: (u64, u64), b: (u64, u64)) -> u32 {
    hamming(a.0, b.0)
        .min(hamming(a.1, b.0))
        .min(hamming(a.0, b.1))
        .min(hamming(a.1, b.1))
}

fn gray_at(data: &[u8], i: usize) -> f32 {
    let p = &data[i * 4..i * 4 + 4];
    let a = f32::from(p[3]) / 255.0;
    let v = 0.299 * f32::from(p[0]) + 0.587 * f32::from(p[1]) + 0.114 * f32::from(p[2]);
    v * a + 128.0 * (1.0 - a)
}

/// 面积平均到 32×32 的灰度格；输入为空或长度不符时返回 None。
fn gray_grid(img: &RgbaView, rx: usize, ry: usize, rw: usize, rh: usize) -> Option<[[f32; N]; N]> {
    let (w, h) = (img.width as usize, img.height as usize);
    let len = w.checked_mul(h)?.checked_mul(4)?;
    if rw == 0 || rh == 0 || img.data.len() != len {
        return None;
    }
    // 面积平均到 32×32（小图时每格至少取一个像素）
    let mut grid = [[0f32; N]; N];
    for (ty, row) in grid.iter_mut().enumerate() {
        let y0 = ty * rh / N;
        let y1 = ((ty + 1) * rh / N).max(y0 + 1);
        for (tx, cell) in row.iter_mut().enumerate() {
            let x0 = tx * rw / N;
            let x1 = ((tx + 1) * rw / N).max(x0 + 1);
            let mut sum = 0f32;
            for y in y0..y1 {
                for x in x0..x1 {
                    sum += gray_at(img.data, (ry + y) * w + rx + x);
                }
            }
            *cell = sum / ((y1 - y0) * (x1 - x0)) as f32;
        }
    }
    Some(grid)
}

/// 灰度标准差低于此值的图算“平的”（纯色、几乎没有结构）：它们的指纹是浮点噪声。
const FLAT_STD: f32 = 2.0;

/// 32×32 灰度的标准差 < 2.0（纯色或几乎没有结构）。空输入或长度不符也算平的。
pub fn is_flat(img: RgbaView) -> bool {
    let Some(grid) = gray_grid(&img, 0, 0, img.width as usize, img.height as usize) else {
        return true;
    };
    let n = (N * N) as f32;
    let mean = grid.iter().flatten().sum::<f32>() / n;
    let var = grid
        .iter()
        .flatten()
        .map(|v| (v - mean).powi(2))
        .sum::<f32>()
        / n;
    var.sqrt() < FLAT_STD
}

fn hash_rect(img: &RgbaView, rx: usize, ry: usize, rw: usize, rh: usize) -> u64 {
    let Some(grid) = gray_grid(img, rx, ry, rw, rh) else {
        return 0;
    };
    // 余弦表：cos[k][n] = cos((2n+1)kπ/64)，只要前 8 个频率
    let mut cos = [[0f32; N]; K];
    for (k, r) in cos.iter_mut().enumerate() {
        for (n, c) in r.iter_mut().enumerate() {
            *c = (((2 * n + 1) * k) as f32 * std::f32::consts::PI / (2 * N) as f32).cos();
        }
    }
    // 先对行做 DCT（只留前 8 个频率），再对列做
    let mut rows = [[0f32; K]; N];
    for y in 0..N {
        for u in 0..K {
            rows[y][u] = (0..N).map(|x| grid[y][x] * cos[u][x]).sum();
        }
    }
    let mut coefs = [0f32; K * K];
    for v in 0..K {
        for u in 0..K {
            coefs[v * K + u] = (0..N).map(|y| rows[y][u] * cos[v][y]).sum();
        }
    }
    let ac = &coefs[1..];
    let mut sorted = ac.to_vec();
    sorted.sort_by(f32::total_cmp);
    let median = sorted[sorted.len() / 2];
    ac.iter().enumerate().fold(
        0u64,
        |bits, (i, &c)| if c > median { bits | 1 << i } else { bits },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 确定性的低频噪声图：8×8 随机块放大到 w×h。
    fn blocks(seed: u64, w: usize, h: usize) -> Vec<u8> {
        let mut s = seed;
        let mut cells = [0u8; 64];
        for c in &mut cells {
            s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            *c = 20 + ((s >> 33) % 200) as u8;
        }
        let mut d = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let v = cells[(y * 8 / h) * 8 + x * 8 / w];
                d.extend_from_slice(&[v, v, v, 255]);
            }
        }
        d
    }

    fn view(d: &[u8], w: u32, h: u32) -> RgbaView<'_> {
        RgbaView {
            width: w,
            height: h,
            data: d,
        }
    }

    #[test]
    fn same_image_same_hash() {
        let d = blocks(1, 128, 96);
        assert_eq!(phash(view(&d, 128, 96)), phash(view(&d, 128, 96)));
        assert_eq!(
            phash_center(view(&d, 128, 96)),
            phash_center(view(&d, 128, 96))
        );
    }

    #[test]
    fn brightness_shift_is_close() {
        let d = blocks(2, 128, 96);
        let mut b = d.clone();
        for p in b.chunks_exact_mut(4) {
            for c in &mut p[..3] {
                *c = c.saturating_add(10);
            }
        }
        let dist = hamming(phash(view(&d, 128, 96)), phash(view(&b, 128, 96)));
        assert!(dist <= 4, "dist {dist}");
    }

    #[test]
    fn horizontal_flip_is_far() {
        let (w, h) = (128usize, 96usize);
        let d = blocks(3, w, h);
        let mut f = d.clone();
        for y in 0..h {
            for x in 0..w {
                f[(y * w + x) * 4..][..4].copy_from_slice(&d[(y * w + w - 1 - x) * 4..][..4]);
            }
        }
        let dist = hamming(phash(view(&d, 128, 96)), phash(view(&f, 128, 96)));
        assert!(dist >= 20, "dist {dist}");
    }

    #[test]
    fn unrelated_images_are_far() {
        let a = blocks(10, 128, 96);
        let b = blocks(99, 128, 96);
        let dist = hamming(phash(view(&a, 128, 96)), phash(view(&b, 128, 96)));
        assert!(dist >= 20, "dist {dist}");
    }

    #[test]
    fn pair_distance_takes_minimum() {
        let a = (0xFFFF_0000_FFFF_0000u64, 0x1234_5678_9ABC_DEF0u64);
        let b = (0x1234_5678_9ABC_DEF0u64, 0u64);
        assert_eq!(pair_distance(a, b), 0);
        assert_eq!(pair_distance((1, 2), (1, 2)), 0);
        assert_eq!(hamming(0b1011, 0b0001), 2);
    }

    #[test]
    fn cropped_edges_match_center() {
        // 外圈 5% 之外的内容相同，边缘内容不同：中间 90% 指纹应相同
        let (w, h) = (200usize, 200usize);
        let mut a = vec![255u8; w * h * 4];
        let mut b = a.clone();
        for y in 0..h {
            for x in 0..w {
                let inner = (10..190).contains(&x) && (10..190).contains(&y);
                let v = if inner {
                    ((x / 20 + y / 20) * 25 % 256) as u8
                } else {
                    0
                };
                a[(y * w + x) * 4..][..3].copy_from_slice(&[v, v, v]);
                b[(y * w + x) * 4..][..3].copy_from_slice(&[v, v, v]);
                if !inner {
                    b[(y * w + x) * 4..][..3].copy_from_slice(&[255, 255, 255]);
                }
            }
        }
        assert_eq!(
            phash_center(view(&a, 200, 200)),
            phash_center(view(&b, 200, 200))
        );
    }

    #[test]
    fn solid_colors_are_flat_textured_is_not() {
        let solid = |c: [u8; 4]| c.repeat(64 * 48);
        for c in [[255, 0, 0, 255], [10, 200, 30, 255], [0, 0, 0, 0]] {
            let d = solid(c);
            assert!(is_flat(view(&d, 64, 48)));
        }
        let t = blocks(5, 128, 96);
        assert!(!is_flat(view(&t, 128, 96)));
        assert!(is_flat(view(&[], 0, 0)));
    }

    #[test]
    fn degenerate_inputs_return_zero() {
        assert_eq!(phash(view(&[], 0, 0)), 0);
        assert_eq!(phash(view(&[1, 2, 3], 1, 1)), 0);
        assert_eq!(phash_center(view(&[], 0, 0)), 0);
        // 1×1 与极小图不 panic
        let _ = phash(view(&[10, 20, 30, 255], 1, 1));
        let _ = phash_center(view(&[10, 20, 30, 255], 1, 1));
        let _ = phash_center(view(&[0; 3 * 2 * 4], 3, 2));
    }

    #[test]
    fn transparent_pixels_count_as_mid_gray() {
        let opaque = [128u8, 128, 128, 255].repeat(16);
        let clear = [0u8, 0, 0, 0].repeat(16);
        assert_eq!(phash(view(&opaque, 4, 4)), phash(view(&clear, 4, 4)));
    }
}
