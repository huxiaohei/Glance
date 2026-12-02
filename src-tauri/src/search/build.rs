//! 建索引的单张任务：读元数据（文件头与提示词）、读特征（主色与两枚指纹）。
//!
//! 只读文件，不写缩略图缓存，不改任何文件。线程与调度在索引线程（后续任务）。

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::model::{F_AI, F_ALPHA, F_ANIMATED, F_GPS, F_MULTIPAGE, F_VECTOR, Fmt, Rec, Stage};
use crate::catalog::details::{file_meta_bytes, head_flags};
use crate::catalog::scan::{Stamp, stamp_of};
use crate::catalog::source::{read_head, read_image};
use crate::decode::{Decoder, Gate};
use crate::thumbs::{ThumbCache, Tier};
use glance_imaging::{RgbaView, features, jpeg_small, pack_lab};

/// 小图的长边（与缩略图 S 档一致）。
const SMALL_EDGE: u32 = 320;
/// 解出小图时放行的像素上限（缓存里的 WebP 与系统给出的缩略图都不会接近它）。
const SMALL_MAX_PIXELS: u64 = 64 << 20;
/// 元数据阶段至多读的字节数：文件头、EXIF、PNG 文本块都在文件开头。
const META_HEAD_MAX: usize = 4 << 20;
/// 读文件期间文件被改写时，最多尝试这么多次。
const ATTEMPTS: usize = 3;
/// 让路时的轮询间隔。
const YIELD_POLL: Duration = Duration::from_millis(50);

/// 建索引的任务：索引线程按根序号与库内相对路径派发。
#[derive(Debug)]
pub enum Job {
    Meta {
        root: usize,
        rel: String,
        path: PathBuf,
    },
    Features {
        root: usize,
        rel: String,
        path: PathBuf,
    },
}

/// 任务结果，由索引线程合并进索引。
#[derive(Debug)]
pub enum JobOut {
    Meta {
        root: usize,
        rel: String,
        rec: Rec,
        prompt: Option<String>,
        /// 相机名；字典序号由索引线程分配。
        camera: Option<String>,
    },
    Features {
        root: usize,
        rel: String,
        size: u64,
        mtime_ms: i64,
        colors: Vec<([u8; 3], u8)>,
        alpha_share: u8,
        hash: Option<(u64, u64)>,
        stage: Stage,
    },
    Gone {
        root: usize,
        rel: String,
    },
}

/// 文件已不在。
#[derive(Debug, PartialEq, Eq)]
pub struct Gone;

/// [`run_meta`] 的结果。`rec.rel` 为空、`rec.camera` 为 0：调用方填入相对路径、把 `camera` 名换成字典序号。
#[derive(Debug)]
pub struct MetaOut {
    pub rec: Rec,
    pub prompt: Option<String>,
    pub camera: Option<String>,
}

/// [`run_features`] 的结果；字段与 `JobOut::Features` 对应。
#[derive(Debug)]
pub struct FeatOut {
    pub size: u64,
    pub mtime_ms: i64,
    pub colors: Vec<([u8; 3], u8)>,
    pub alpha_share: u8,
    pub hash: Option<(u64, u64)>,
    pub stage: Stage,
}

fn unreadable_rec(stamp: Stamp) -> Rec {
    let mut rec = Rec::listed("", stamp.size, stamp.mtime_ms);
    rec.stage = Stage::Unreadable;
    rec
}

fn is_gone(e: &std::io::Error) -> bool {
    matches!(
        e.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
    )
}

/// 只读了文件开头一段时，这些结果说明要的信息很可能在前缀之外。
fn needs_full_read(
    head: &crate::catalog::details::HeadFlags,
    meta: &crate::catalog::details::FileMeta,
) -> bool {
    meta.dims.is_none()
        || (matches!(head.fmt, Some(Fmt::Heic | Fmt::Heif | Fmt::Avif)) && meta.shot_ms.is_none())
}

/// 读一张图的元数据：尺寸与拍摄时间、格式与标志位、相机名、AI 提示词。
/// 文件不在返回 `Gone`；读不出（权限、PSD 无法精简等）或读的过程中一直在变，得到 `Stage::Unreadable` 的记录。
/// `rec.fmt` 在 HEIC 与 HEIF 间按扩展名区分（内容上两者同族）。
pub fn run_meta(path: &Path) -> Result<MetaOut, Gone> {
    for _ in 0..ATTEMPTS {
        let stamp = stamp_of(path).ok_or(Gone)?;
        let (bytes, file_len) = match read_head(path, META_HEAD_MAX) {
            Ok(r) => (r.bytes, r.file_len),
            Err(e) if is_gone(&e) => return Err(Gone),
            Err(_) => {
                return Ok(MetaOut {
                    rec: unreadable_rec(stamp),
                    prompt: None,
                    camera: None,
                });
            }
        };
        // 解析库万一 panic，也只算这张没有元数据。
        // 尺寸、拍摄时间、文件头与提示词都出自同一份字节。
        let parse = |bytes: &[u8], file_len: u64| {
            catch_unwind(AssertUnwindSafe(|| {
                (
                    head_flags(bytes),
                    glance_imaging::aiinfo::read(bytes),
                    file_meta_bytes(bytes, file_len),
                )
            }))
            .unwrap_or_default()
        };
        let mut parsed = parse(&bytes, file_len);
        // 大文件的信息可能在前缀之外（TIFF 的目录常在文件尾，HEIF 的 EXIF 块在 mdat 里，
        // SVG 超过前缀）：前缀里没拿到就整读一次重算。
        if (bytes.len() as u64) < file_len && needs_full_read(&parsed.0, &parsed.2) {
            match read_image(path) {
                Ok(full) => parsed = parse(&full.bytes, full.file_len),
                Err(e) if is_gone(&e) => return Err(Gone),
                Err(_) => {}
            }
        }
        let (head, ai, meta) = parsed;
        if stamp_of(path) != Some(stamp) {
            continue;
        }
        let mut rec = Rec::listed("", stamp.size, stamp.mtime_ms);
        let (w, h) = meta.dims.unwrap_or((0, 0));
        rec.w = w;
        rec.h = h;
        rec.shot_ms = meta.shot_ms;
        rec.fmt = match head.fmt {
            Some(Fmt::Heic)
                if path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("heif")) =>
            {
                Some(Fmt::Heif)
            }
            f => f,
        };
        for (on, bit) in [
            (head.alpha, F_ALPHA),
            (head.animated, F_ANIMATED),
            (head.gps, F_GPS),
            (ai.is_some(), F_AI),
            (head.multipage, F_MULTIPAGE),
            (head.vector, F_VECTOR),
        ] {
            if on {
                rec.flags |= bit;
            }
        }
        rec.stage = Stage::Meta;
        return Ok(MetaOut {
            rec,
            prompt: ai.map(|a| a.prompt),
            camera: head.camera,
        });
    }
    let stamp = stamp_of(path).ok_or(Gone)?;
    Ok(MetaOut {
        rec: unreadable_rec(stamp),
        prompt: None,
        camera: None,
    })
}

/// 读一张图的特征：主色（至多 6 个）、透明占比、两枚指纹；见 [`run_features_with`]。
pub fn run_features(path: &Path, thumbs: &ThumbCache, decoder: Decoder) -> Result<FeatOut, Gone> {
    run_features_with(path, thumbs, decoder, &mut |_| {})
}

/// 小图来源依次是：缩略图缓存里的 320 档（只读，不写）、JPEG 的缩小解码、`decoder.thumbnail`。
/// 缺系统组件、没有预览图、解码失败（含 panic）都得到 `Stage::Unreadable`。
/// 读文件前后状态（大小与修改时间）变了就丢弃重来，最多 3 次，仍在变则 Unreadable。
/// `after_read` 在读完、解码完之后调用，测试借此在两次查看文件状态之间改写文件。
pub fn run_features_with(
    path: &Path,
    thumbs: &ThumbCache,
    decoder: Decoder,
    after_read: &mut dyn FnMut(&Path),
) -> Result<FeatOut, Gone> {
    for _ in 0..ATTEMPTS {
        let stamp = stamp_of(path).ok_or(Gone)?;
        let key = ThumbCache::key_for_stamp(path, stamp, Tier::S);
        // 缓存键本身就含这份状态，命中时没有读原图，不必再比一次。
        let cached = thumbs.get(&key).and_then(|webp| decode_small(&webp));
        let small = match cached {
            Some(s) => Some(s),
            None => {
                let bytes = match read_image(path) {
                    Ok(r) => r.bytes,
                    Err(e) if is_gone(&e) => return Err(Gone),
                    Err(_) => return Ok(unreadable(stamp)),
                };
                let made = catch_unwind(AssertUnwindSafe(|| small_from_bytes(&bytes, decoder)))
                    .unwrap_or(None);
                after_read(path);
                if stamp_of(path) != Some(stamp) {
                    continue;
                }
                made
            }
        };
        let Some(small) = small else {
            return Ok(unreadable(stamp));
        };
        let feats = catch_unwind(AssertUnwindSafe(|| {
            features(RgbaView {
                width: small.width,
                height: small.height,
                data: &small.rgba,
            })
        }));
        let Ok(f) = feats else {
            return Ok(unreadable(stamp));
        };
        let colors = f
            .palette
            .swatches
            .iter()
            .map(|s| (pack_lab(s.lab), (s.share * 255.0).round() as u8))
            .collect();
        return Ok(FeatOut {
            size: stamp.size,
            mtime_ms: stamp.mtime_ms,
            colors,
            alpha_share: (f.palette.alpha_share * 255.0).round() as u8,
            hash: (!f.flat).then_some((f.hash_full, f.hash_center)),
            stage: Stage::Featured,
        });
    }
    let stamp = stamp_of(path).ok_or(Gone)?;
    Ok(unreadable(stamp))
}

fn unreadable(stamp: Stamp) -> FeatOut {
    FeatOut {
        size: stamp.size,
        mtime_ms: stamp.mtime_ms,
        colors: Vec::new(),
        alpha_share: 0,
        hash: None,
        stage: Stage::Unreadable,
    }
}

fn decode_small(webp: &[u8]) -> Option<glance_imaging::Decoded> {
    glance_imaging::decode_rgba(webp, SMALL_MAX_PIXELS).ok()
}

pub(super) fn small_from_bytes(bytes: &[u8], decoder: Decoder) -> Option<glance_imaging::Decoded> {
    if let Some(d) = jpeg_small(bytes, SMALL_EDGE) {
        return Some(d);
    }
    let thumb = decoder.thumbnail(bytes, SMALL_EDGE).ok()?;
    decode_small(&thumb.webp)
}

/// 显示通道有在途解码时等它空闲（每 50 ms 看一次），建索引的线程取下一个任务前调用。
pub fn yield_to_display(gate: &Gate) {
    while !gate.is_idle() {
        std::thread::sleep(YIELD_POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::details::testimg::{self, V};
    use glance_imaging::srgb_to_oklab;
    use glance_imaging::testkit::{GPS_SAMPLES, color_blocks, gps_exif, jpeg_with_exif};
    use std::cell::Cell;

    fn crc32(data: &[u8]) -> u32 {
        let mut c = !0u32;
        for &b in data {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
        }
        !c
    }

    /// 在 IHDR 之后插入一个 tEXt 块。
    fn with_text(png: &[u8], key: &str, val: &str) -> Vec<u8> {
        let at = 8 + 25; // 签名 + IHDR（4 + 4 + 13 + 4）
        let mut body = b"tEXt".to_vec();
        body.extend(key.as_bytes());
        body.push(0);
        body.extend(val.as_bytes());
        let mut out = png[..at].to_vec();
        out.extend((body.len() as u32 - 4).to_be_bytes());
        out.extend(&body);
        out.extend(crc32(&body).to_be_bytes());
        out.extend(&png[at..]);
        out
    }

    /// 图片目录、缓存目录（须一直拿着，离开作用域才清掉）、缓存。
    fn setup() -> (tempfile::TempDir, tempfile::TempDir, ThumbCache) {
        let cache_dir = tempfile::tempdir().unwrap();
        let cache = ThumbCache::new(cache_dir.path().to_path_buf());
        (tempfile::tempdir().unwrap(), cache_dir, cache)
    }

    fn blocks_png() -> Vec<u8> {
        color_blocks(
            64,
            32,
            &[
                ([255, 0, 0, 255], 0.5),
                ([0, 0, 255, 255], 0.3),
                ([0, 0, 0, 0], 0.2),
            ],
        )
    }

    #[test]
    fn meta_png_with_ai_text_and_alpha() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.png");
        std::fs::write(
            &p,
            with_text(&blocks_png(), "parameters", "neon cat\nSteps: 20"),
        )
        .unwrap();
        let out = run_meta(&p).unwrap();
        assert_eq!(out.rec.fmt, Some(Fmt::Png));
        assert_eq!(out.rec.flags & (F_ALPHA | F_AI), F_ALPHA | F_AI);
        assert_eq!(out.prompt.as_deref(), Some("neon cat"));
        assert_eq!((out.rec.w, out.rec.h), (64, 32));
        assert_eq!(out.rec.stage, Stage::Meta);
        let st = stamp_of(&p).unwrap();
        assert_eq!((out.rec.size, out.rec.mtime_ms), (st.size, st.mtime_ms));
    }

    #[test]
    fn meta_jpeg_with_gps_and_camera() {
        let dir = tempfile::tempdir().unwrap();
        let g = dir.path().join("g.jpg");
        std::fs::write(&g, jpeg_with_exif(&gps_exif(&GPS_SAMPLES[0].1))).unwrap();
        let out = run_meta(&g).unwrap();
        assert_eq!(out.rec.fmt, Some(Fmt::Jpeg));
        assert_ne!(out.rec.flags & F_GPS, 0);
        assert_eq!(out.rec.flags & F_AI, 0);
        assert_eq!(out.camera, None);

        let c = dir.path().join("c.jpg");
        let tiff = testimg::tiff(
            &[
                (testimg::MAKE, V::Ascii("Canon")),
                (testimg::MODEL, V::Ascii("EOS R5")),
            ],
            &[],
        );
        std::fs::write(&c, testimg::jpeg_with_exif(16, 8, &tiff)).unwrap();
        let out = run_meta(&c).unwrap();
        assert_eq!(out.camera.as_deref(), Some("Canon EOS R5"));
        assert_eq!(out.rec.flags & F_GPS, 0);
    }

    #[test]
    fn meta_of_a_big_jpeg_comes_from_the_head_only() {
        let dir = tempfile::tempdir().unwrap();
        let tiff = testimg::tiff(
            &[(testimg::MODEL, V::Ascii("X1"))],
            &[(0x9003, V::Ascii("2021:03:04 05:06:07"))],
        );
        let mut bytes = testimg::jpeg_with_exif(16, 8, &tiff);
        // 4 MiB 之后全是垃圾：只读文件头的话不受影响
        bytes.resize(6 << 20, 0xFF);
        let p = dir.path().join("big.jpg");
        std::fs::write(&p, &bytes).unwrap();
        let out = run_meta(&p).unwrap();
        assert_eq!(out.rec.stage, Stage::Meta);
        assert_eq!((out.rec.w, out.rec.h), (16, 8));
        assert_eq!(out.rec.shot_ms, Some(1_614_834_367_000));
        assert_eq!(out.camera.as_deref(), Some("X1"));
        assert_eq!(out.rec.size, 6 << 20);
    }

    #[test]
    fn meta_of_a_tiff_with_its_directory_at_the_end() {
        let dir = tempfile::tempdir().unwrap();
        // tiff 库先写像素、最后写目录：6 MB 的像素把目录推到 4 MiB 之后
        let bytes = glance_imaging::testkit::tiff_rgb16(1200, 800, Some(6));
        assert!(bytes.len() > META_HEAD_MAX);
        let p = dir.path().join("big.tif");
        std::fs::write(&p, &bytes).unwrap();
        let out = run_meta(&p).unwrap();
        assert_eq!(out.rec.fmt, Some(Fmt::Tiff));
        // 方向 6 转 90°：宽高对调
        assert_eq!((out.rec.w, out.rec.h), (800, 1200));
    }

    #[test]
    fn meta_missing_file_is_gone_and_heif_extension_picks_fmt() {
        let dir = tempfile::tempdir().unwrap();
        assert!(run_meta(&dir.path().join("none.png")).is_err());
        let mut bytes = glance_imaging::heif::testkit::ftyp(b"heic", &[*b"mif1", *b"heic"]);
        bytes.extend_from_slice(&[0; 64]);
        let p = dir.path().join("a.heif");
        std::fs::write(&p, &bytes).unwrap();
        assert_eq!(run_meta(&p).unwrap().rec.fmt, Some(Fmt::Heif));
        let p = dir.path().join("a.heic");
        std::fs::write(&p, &bytes).unwrap();
        assert_eq!(run_meta(&p).unwrap().rec.fmt, Some(Fmt::Heic));
    }

    #[test]
    fn features_pick_dominant_colors() {
        let (dir, _cache_dir, thumbs) = setup();
        let p = dir.path().join("a.png");
        std::fs::write(&p, blocks_png()).unwrap();
        let f = run_features(&p, &thumbs, Decoder::SYSTEM).unwrap();
        assert_eq!(f.stage, Stage::Featured);
        assert!(f.hash.is_some());
        // 小图经有损 WebP 绕了一圈，色块边缘会多出几个占比极小的杂色：只看前两名。
        assert!(f.colors.len() >= 2, "{:?}", f.colors);
        let near = |c: &([u8; 3], u8), rgb: [u8; 3]| {
            glance_imaging::delta_e(glance_imaging::unpack_lab(c.0), srgb_to_oklab(rgb)) < 0.06
        };
        assert!(near(&f.colors[0], [255, 0, 0]), "{:?}", f.colors);
        assert!(near(&f.colors[1], [0, 0, 255]), "{:?}", f.colors);
        assert!(
            (i32::from(f.colors[0].1) - 159).abs() <= 10,
            "{:?}",
            f.colors
        );
        assert!(
            (i32::from(f.colors[1].1) - 96).abs() <= 10,
            "{:?}",
            f.colors
        );
        assert!(
            (i32::from(f.alpha_share) - 51).abs() <= 6,
            "{}",
            f.alpha_share
        );
    }

    #[test]
    fn flat_image_has_no_hash() {
        let (dir, _cache_dir, thumbs) = setup();
        let p = dir.path().join("flat.png");
        std::fs::write(&p, color_blocks(32, 32, &[([10, 200, 30, 255], 1.0)])).unwrap();
        let f = run_features(&p, &thumbs, Decoder::SYSTEM).unwrap();
        assert_eq!(f.stage, Stage::Featured);
        assert_eq!(f.hash, None);
    }

    #[test]
    fn cached_thumbnail_is_used_without_reading_the_original() {
        let (dir, _cache_dir, thumbs) = setup();
        let p = dir.path().join("a.png");
        std::fs::write(&p, blocks_png()).unwrap();
        // 缓存里的 320 档是纯绿，原图是红蓝：结果出自缓存。
        let green =
            glance_imaging::make_thumbnail(&color_blocks(64, 32, &[([0, 255, 0, 255], 1.0)]), 320)
                .unwrap();
        let key = ThumbCache::key_for_stamp(&p, stamp_of(&p).unwrap(), Tier::S);
        thumbs.put(&key, &green.webp).unwrap();
        let reads = Cell::new(0);
        let f = run_features_with(&p, &thumbs, Decoder::SYSTEM, &mut |_| {
            reads.set(reads.get() + 1)
        })
        .unwrap();
        assert_eq!(reads.get(), 0);
        assert_eq!(f.stage, Stage::Featured);
        assert_eq!(f.colors.len(), 1);
        let g = glance_imaging::unpack_lab(f.colors[0].0);
        assert!(glance_imaging::delta_e(g, srgb_to_oklab([0, 255, 0])) < 0.05);
    }

    #[test]
    fn does_not_write_to_the_thumbnail_cache() {
        let (dir, _cache_dir, thumbs) = setup();
        let p = dir.path().join("a.png");
        std::fs::write(&p, blocks_png()).unwrap();
        run_features(&p, &thumbs, Decoder::SYSTEM).unwrap();
        let key = ThumbCache::key_for_stamp(&p, stamp_of(&p).unwrap(), Tier::S);
        assert!(!thumbs.contains(&key));
    }

    #[test]
    fn broken_file_is_unreadable_and_missing_is_gone() {
        let (dir, _cache_dir, thumbs) = setup();
        let p = dir.path().join("bad.png");
        std::fs::write(&p, b"\x89PNG\r\n\x1a\nnot really").unwrap();
        let f = run_features(&p, &thumbs, Decoder::SYSTEM).unwrap();
        assert_eq!(f.stage, Stage::Unreadable);
        assert!(f.colors.is_empty());
        assert!(run_features(&dir.path().join("none.png"), &thumbs, Decoder::SYSTEM).is_err());
    }

    #[test]
    fn no_codec_is_unreadable() {
        let (dir, _cache_dir, thumbs) = setup();
        let p = dir.path().join("a.heic");
        let mut bytes = glance_imaging::heif::testkit::ftyp(b"heic", &[*b"mif1", *b"heic"]);
        bytes.extend_from_slice(&[0; 64]);
        std::fs::write(&p, bytes).unwrap();
        let f = run_features(&p, &thumbs, crate::decode::no_codec_decoder()).unwrap();
        assert_eq!(f.stage, Stage::Unreadable);
    }

    #[test]
    fn rewrite_during_read_retries_with_new_content() {
        let (dir, _cache_dir, thumbs) = setup();
        let p = dir.path().join("a.png");
        std::fs::write(&p, color_blocks(32, 32, &[([255, 0, 0, 255], 1.0)])).unwrap();
        let n = Cell::new(0);
        let f = run_features_with(&p, &thumbs, Decoder::SYSTEM, &mut |path| {
            if n.get() == 0 {
                // 换内容并让大小变化，保证状态不同
                std::fs::write(path, color_blocks(48, 48, &[([0, 0, 255, 255], 1.0)])).unwrap();
            }
            n.set(n.get() + 1);
        })
        .unwrap();
        assert_eq!(n.get(), 2);
        assert_eq!(f.stage, Stage::Featured);
        let st = stamp_of(&p).unwrap();
        assert_eq!((f.size, f.mtime_ms), (st.size, st.mtime_ms));
        let c = glance_imaging::unpack_lab(f.colors[0].0);
        assert!(glance_imaging::delta_e(c, srgb_to_oklab([0, 0, 255])) < 0.05);
    }

    #[test]
    fn yield_returns_immediately_on_an_idle_gate() {
        let gate = Gate::new(2);
        assert!(gate.is_idle());
        yield_to_display(&gate);
    }
}
