//! 把一张小图（长边 ≤ 320）的主色板与感知指纹打包成索引条目。

use crate::encode::RgbaView;
use crate::palette::{Palette, dominant_colors};
use crate::phash::{is_flat, phash, phash_center};

/// 相似图：距离不超过它。
pub const SIMILAR_MAX: u32 = 22;
/// 近重复：距离不超过它。
pub const NEAR_DUP_MAX: u32 = 10;
/// 近重复还要求两张图的像素数相差不超过这个比例。
pub const NEAR_DUP_RATIO: f32 = 0.06;

/// 一张图的索引特征：主色板、整幅与中间 90% 的感知指纹、是否“平的”。
pub struct Features {
    pub palette: Palette,
    pub hash_full: u64,
    pub hash_center: u64,
    pub flat: bool,
}

/// 输入是长边 ≤ 320 的小图（调用方负责缩小）。`flat` 取自 [`is_flat`]：纯色等没有结构的图
/// 指纹只是浮点噪声，查相似时调用方应跳过它们。
pub fn features(img: RgbaView) -> Features {
    Features {
        palette: dominant_colors(RgbaView {
            width: img.width,
            height: img.height,
            data: img.data,
        }),
        hash_full: phash(RgbaView {
            width: img.width,
            height: img.height,
            data: img.data,
        }),
        hash_center: phash_center(RgbaView {
            width: img.width,
            height: img.height,
            data: img.data,
        }),
        flat: is_flat(img),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::similar_set;
    use crate::thumb::Decoded;
    use crate::{decode_rgba, pair_distance};
    use crate::{phash, phash_center};

    fn view(d: &Decoded) -> RgbaView<'_> {
        RgbaView {
            width: d.width,
            height: d.height,
            data: &d.rgba,
        }
    }

    /// 样张与（整幅、中间）指纹只算一次，两条排名测试共用。主色板在调试构建里很慢
    /// （一张约 150 ms），排名只看指纹，所以这里不算它；`features` 的打包由 `packs_all_parts` 覆盖。
    fn hashes() -> &'static [(String, (u64, u64))] {
        static C: std::sync::OnceLock<Vec<(String, (u64, u64))>> = std::sync::OnceLock::new();
        C.get_or_init(|| {
            similar_set(7)
                .into_iter()
                .map(|(n, b)| {
                    let d = decode_rgba(&b, u64::MAX).unwrap();
                    (n, (phash(view(&d)), phash_center(view(&d))))
                })
                .collect()
        })
    }

    #[test]
    fn variants_rank_top5() {
        let set = hashes();
        let fs: Vec<_> = set.iter().map(|(_, h)| *h).collect();
        let mut worst = 0;
        for base in 0..20 {
            let me = format!("b{base:02}_orig");
            let qi = set.iter().position(|(n, _)| n.starts_with(&me)).unwrap();
            let mut order: Vec<usize> = (0..set.len()).collect();
            order.sort_by_key(|&i| (pair_distance(fs[qi], fs[i]), i));
            let prefix = format!("b{base:02}_");
            for &i in &order[..6] {
                assert!(
                    set[i].0.starts_with(&prefix),
                    "{} 的前 6 名里有 {}",
                    me,
                    set[i].0
                );
                let dist = pair_distance(fs[qi], fs[i]);
                assert!(dist <= SIMILAR_MAX, "{} 与 {} 距离 {dist}", me, set[i].0);
                worst = worst.max(dist);
            }
        }
        eprintln!("变体最大距离 {worst}");
    }

    #[test]
    fn near_dup_excludes_distractors() {
        let set = hashes();
        let fs: Vec<_> = set.iter().map(|(_, h)| *h).collect();
        let mut best = u32::MAX;
        for (i, (ni, _)) in set.iter().enumerate() {
            if !ni.starts_with('b') {
                continue;
            }
            for (j, (nj, _)) in set.iter().enumerate() {
                if !nj.starts_with('d') {
                    continue;
                }
                let d = pair_distance(fs[i], fs[j]);
                best = best.min(d);
            }
        }
        eprintln!("干扰图与底图最小距离 {best}");
        assert!(best > NEAR_DUP_MAX, "最小 {best}");
    }

    #[test]
    fn flat_flag() {
        let solid = |c: [u8; 4]| c.repeat(64 * 64);
        let (a, b) = (solid([255, 0, 0, 255]), solid([0, 0, 255, 255]));
        fn view(d: &[u8]) -> RgbaView<'_> {
            RgbaView {
                width: 64,
                height: 64,
                data: d,
            }
        }
        assert!(features(view(&a)).flat);
        assert!(features(view(&b)).flat);
        let t = crate::testkit::texture(3, 128, 96);
        let f = features(RgbaView {
            width: 128,
            height: 96,
            data: &t,
        });
        assert!(!f.flat);
    }

    #[test]
    fn packs_all_parts() {
        let t = crate::testkit::texture(3, 128, 96);
        let d = Decoded {
            width: 128,
            height: 96,
            rgba: t,
        };
        let f = features(view(&d));
        assert!(!f.palette.swatches.is_empty());
        assert_eq!(f.hash_full, phash(view(&d)));
        assert_eq!(f.hash_center, phash_center(view(&d)));
    }
}
