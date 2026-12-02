//! JPEG 缩小解码：让 libjpeg 在 DCT 域按 1/2、1/4、1/8 缩小，大图出特征时省下大部分解码时间。

use std::io::Cursor;
use std::panic::{AssertUnwindSafe, catch_unwind};

use image::{DynamicImage, ImageDecoder, ImageReader, RgbaImage};

use crate::thumb::Decoded;

/// 用 libjpeg 的 DCT 域缩小解码，选分母 n ∈ {1, 2, 4, 8} 中最大的、使长边仍 ≥ `max_edge` 的那个
/// （原图不够大时 n = 1，不放大），再按 EXIF 方向摆正（与缩略图同一套：`image` 的解码器读方向）。
/// 不是 JPEG、CMYK 等无法直接转 RGB 的、或任何一步出错（含 panic）都返回 `None`，
/// 调用方退回完整解码。
pub fn jpeg_small(bytes: &[u8], max_edge: u32) -> Option<Decoded> {
    if !bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return None;
    }
    catch_unwind(AssertUnwindSafe(|| decode(bytes, max_edge)))
        .ok()
        .flatten()
}

fn decode(bytes: &[u8], max_edge: u32) -> Option<Decoded> {
    let mut dec = mozjpeg::Decompress::new_mem(bytes).ok()?;
    if !matches!(
        dec.color_space(),
        mozjpeg::ColorSpace::JCS_YCbCr
            | mozjpeg::ColorSpace::JCS_RGB
            | mozjpeg::ColorSpace::JCS_GRAYSCALE
    ) {
        return None;
    }
    let long = dec.width().max(dec.height()) as u64;
    // libjpeg 的缩小尺寸是 ceil(边长 × 分子 / 8)
    let n = [8u64, 4, 2, 1]
        .into_iter()
        .find(|n| (long * (8 / n)).div_ceil(8) >= u64::from(max_edge))
        .unwrap_or(1);
    dec.scale((8 / n) as u8);
    let mut started = dec.rgba().ok()?;
    let (w, h) = (started.width(), started.height());
    let rgba = started.read_scanlines::<u8>().ok()?;
    if w == 0 || h == 0 || rgba.len() != w * h * 4 {
        return None;
    }
    let mut img = DynamicImage::ImageRgba8(RgbaImage::from_raw(w as u32, h as u32, rgba)?);
    if let Some(o) = orientation(bytes) {
        img.apply_orientation(o);
    }
    let img = img.into_rgba8();
    Some(Decoded {
        width: img.width(),
        height: img.height(),
        rgba: img.into_raw(),
    })
}

fn orientation(bytes: &[u8]) -> Option<image::metadata::Orientation> {
    let mut decoder = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_decoder()
        .ok()?;
    decoder.orientation().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encode::{RgbaView, encode_jpeg};

    fn tiff_orientation(o: u16) -> Vec<u8> {
        let mut t = b"MM\0*\0\0\0\x08".to_vec();
        t.extend(1u16.to_be_bytes());
        t.extend(0x0112u16.to_be_bytes());
        t.extend(3u16.to_be_bytes());
        t.extend(1u32.to_be_bytes());
        t.extend(o.to_be_bytes());
        t.extend([0, 0]);
        t.extend(0u32.to_be_bytes());
        t
    }

    fn jpeg(w: u32, h: u32, exif: Option<&[u8]>) -> Vec<u8> {
        let data = [90u8, 140, 200, 255].repeat((w * h) as usize);
        encode_jpeg(
            RgbaView {
                width: w,
                height: h,
                data: &data,
            },
            80,
            [255, 255, 255],
            None,
            exif,
        )
        .unwrap()
    }

    #[test]
    fn jpeg_small_scales() {
        let d = jpeg_small(&jpeg(4000, 3000, None), 320).unwrap();
        let long = d.width.max(d.height);
        assert!((320..640).contains(&long), "长边 {long}");
        assert_eq!(d.rgba.len(), (d.width * d.height * 4) as usize);
        // 不够缩的情况：max_edge 大于原图时不放大
        let s = jpeg_small(&jpeg(200, 100, None), 320).unwrap();
        assert_eq!((s.width, s.height), (200, 100));
    }

    #[test]
    fn jpeg_small_applies_orientation() {
        let t = tiff_orientation(6);
        let d = jpeg_small(&jpeg(4000, 3000, Some(&t)), 320).unwrap();
        assert!(d.width < d.height, "{}×{}", d.width, d.height);
    }

    #[test]
    fn non_jpeg_and_garbage_return_none() {
        assert!(jpeg_small(b"not a jpeg", 320).is_none());
        let png = crate::testkit::color_blocks(8, 8, &[([1, 2, 3, 255], 1.0)]);
        assert!(jpeg_small(&png, 320).is_none());
    }
}
