use std::io::Cursor;

use fast_image_resize::images::Image;
use fast_image_resize::{MulDiv, PixelType, ResizeOptions, Resizer};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};

use crate::edit::{SrcFormat, src_format_of};
use crate::encode::{RgbaView, encode_webp};
use crate::error::ImagingError;
use crate::{psd, svg, tga};

const THUMB_QUALITY: u8 = 80;

/// 缩略图：宽高（像素）与有损 WebP 编码后的字节。
pub struct Thumbnail {
    pub width: u32,
    pub height: u32,
    pub webp: Vec<u8>,
}

/// bytes 是整个图片文件的内容。长边缩到不超过 max_edge，不放大；
/// 应用 EXIF 方向；动图取第一帧；输出有损 WebP（质量 80），保留透明通道。
pub fn make_thumbnail(bytes: &[u8], max_edge: u32) -> Result<Thumbnail, ImagingError> {
    if max_edge == 0 {
        return Err(ImagingError::InvalidMaxEdge);
    }
    if src_format_of(bytes) == Some(SrcFormat::Svg) {
        // 直接按长边渲染，不先出 1× 大图再缩；不放大到超过 100%。
        let (w, h) = svg::size(bytes)?;
        let d = svg::render(bytes, svg::Fit::LongEdge(max_edge.min(w.max(h))), u64::MAX)?;
        return thumbnail_from_rgba(d, true, max_edge);
    }
    let img = decode_oriented(bytes, u64::MAX)?;
    let has_alpha = img.color().has_alpha();
    let src = img.into_rgba8();
    let (width, height) = src.dimensions();
    let d = Decoded {
        width,
        height,
        rgba: src.into_raw(),
    };
    thumbnail_from_rgba(d, has_alpha, max_edge)
}

/// 已解码、已转正的 RGBA8 → 缩略图：长边缩到不超过 max_edge（不放大），输出有损 WebP（质量 80）。
/// has_alpha 为 true 时缩放前预乘 alpha，避免透明边缘发黑。
pub fn thumbnail_from_rgba(
    d: Decoded,
    has_alpha: bool,
    max_edge: u32,
) -> Result<Thumbnail, ImagingError> {
    if max_edge == 0 {
        return Err(ImagingError::InvalidMaxEdge);
    }
    let (sw, sh) = (d.width, d.height);
    let (tw, th) = target_size(sw, sh, max_edge);

    let pixels = if (tw, th) == (sw, sh) {
        d.rgba
    } else {
        resize_rgba(d.rgba, (sw, sh), (tw, th), has_alpha)?
    };
    let webp = encode_webp(
        RgbaView {
            width: tw,
            height: th,
            data: &pixels,
        },
        THUMB_QUALITY,
        None,
        None,
    )?;
    Ok(Thumbnail {
        width: tw,
        height: th,
        webp,
    })
}

/// 解码后的图：宽高（像素，已按 EXIF 方向转正）与逐行排列的 RGBA8 像素。
pub struct Decoded {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// 解码并按 EXIF 方向转正；宽 × 高超过 max_pixels 时返回 ImagingError::TooLarge，不解码。动图取第一帧。
pub fn decode_rgba(bytes: &[u8], max_pixels: u64) -> Result<Decoded, ImagingError> {
    let src = decode_oriented(bytes, max_pixels)?.into_rgba8();
    let (width, height) = src.dimensions();
    Ok(Decoded {
        width,
        height,
        rgba: src.into_raw(),
    })
}

/// 解码结果加上源文件内嵌的 ICC 配置文件（没有则为 None）。
pub struct DecodedWithIcc {
    pub decoded: Decoded,
    pub icc: Option<Vec<u8>>,
}

/// 同 decode_rgba，另外取出内嵌 ICC。
pub fn decode_rgba_icc(bytes: &[u8], max_pixels: u64) -> Result<DecodedWithIcc, ImagingError> {
    let (img, icc) = decode_oriented_icc(bytes, max_pixels)?;
    let src = img.into_rgba8();
    let (width, height) = src.dimensions();
    Ok(DecodedWithIcc {
        decoded: Decoded {
            width,
            height,
            rgba: src.into_raw(),
        },
        icc,
    })
}

/// 先从文件头取尺寸，超过 max_pixels 就不再解码；再解码（动图取第一帧）并应用 EXIF 方向。
fn decode_oriented(bytes: &[u8], max_pixels: u64) -> Result<DynamicImage, ImagingError> {
    decode_oriented_icc(bytes, max_pixels).map(|(img, _)| img)
}

fn decode_oriented_icc(
    bytes: &[u8],
    max_pixels: u64,
) -> Result<(DynamicImage, Option<Vec<u8>>), ImagingError> {
    let decode_err = |e: &dyn std::fmt::Display| ImagingError::Decode(e.to_string());

    let fmt = src_format_of(bytes);
    if fmt == Some(SrcFormat::Svg) {
        let Decoded {
            width,
            height,
            rgba,
        } = svg::render(bytes, svg::Fit::Scale(1.0), max_pixels)?;
        let img = image::RgbaImage::from_raw(width, height, rgba)
            .ok_or_else(|| ImagingError::Decode("SVG 像素长度不对".into()))?;
        return Ok((DynamicImage::ImageRgba8(img), None));
    }
    if fmt == Some(SrcFormat::Psd) {
        let d = psd::decode(bytes, max_pixels)?;
        let Decoded {
            width,
            height,
            rgba,
        } = d.decoded;
        let img = image::RgbaImage::from_raw(width, height, rgba)
            .ok_or_else(|| ImagingError::Decode("PSD 像素长度不对".into()))?;
        return Ok((DynamicImage::ImageRgba8(img), rgb_icc_only(d.icc)));
    }
    let is_tga = fmt == Some(SrcFormat::Tga);
    let reader = if is_tga {
        tga::check_size_plausible(bytes)?;
        ImageReader::with_format(Cursor::new(bytes), ImageFormat::Tga)
    } else {
        ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|e| decode_err(&e))?
    };
    let mut decoder = reader.into_decoder().map_err(|e| decode_err(&e))?;
    let (w, h) = decoder.dimensions();
    if u64::from(w) * u64::from(h) > max_pixels {
        return Err(ImagingError::TooLarge);
    }
    let orientation = decoder.orientation().map_err(|e| decode_err(&e))?;
    let icc = rgb_icc_only(decoder.icc_profile().map_err(|e| decode_err(&e))?);
    let mut img = DynamicImage::from_decoder(decoder).map_err(|e| decode_err(&e))?;
    if is_tga && bytes.len() >= 18 && bytes[16] == 16 && bytes[17] & 0x0F == 1 {
        let mut rgba = img.into_rgba8();
        tga::fix_alpha16(bytes, &mut rgba)?;
        img = DynamicImage::ImageRgba8(rgba);
    }
    img.apply_orientation(orientation);
    Ok((img, icc))
}

/// 只保留 RGB 色彩空间的 ICC（头部第 16..20 字节为 `RGB `）：灰度、CMYK 等配置文件
/// 套在已转成 RGB 的像素上会出错，一律丢弃。
pub(crate) fn rgb_icc_only(icc: Option<Vec<u8>>) -> Option<Vec<u8>> {
    icc.filter(|p| p.get(16..20) == Some(b"RGB ".as_slice()))
}

/// 长边缩到 max_edge（不放大），另一边四舍五入且不小于 1。
fn target_size(w: u32, h: u32, max_edge: u32) -> (u32, u32) {
    let long = w.max(h);
    if long <= max_edge {
        return (w, h);
    }
    let scale = |v: u32| {
        ((u64::from(v) * u64::from(max_edge) + u64::from(long) / 2) / u64::from(long)).max(1) as u32
    };
    (scale(w), scale(h))
}

/// 带透明通道时先预乘 alpha、缩放后再还原，避免透明边缘发黑。
fn resize_rgba(
    pixels: Vec<u8>,
    (sw, sh): (u32, u32),
    (tw, th): (u32, u32),
    has_alpha: bool,
) -> Result<Vec<u8>, ImagingError> {
    let err = |e: &dyn std::fmt::Display| ImagingError::Decode(format!("缩放失败：{e}"));
    let mut src = Image::from_vec_u8(sw, sh, pixels, PixelType::U8x4).map_err(|e| err(&e))?;
    let mut dst = Image::new(tw, th, PixelType::U8x4);
    let mul_div = MulDiv::new();
    if has_alpha {
        mul_div
            .multiply_alpha_inplace(&mut src)
            .map_err(|e| err(&e))?;
    }
    Resizer::new()
        .resize(&src, &mut dst, &ResizeOptions::new())
        .map_err(|e| err(&e))?;
    if has_alpha {
        mul_div
            .divide_alpha_inplace(&mut dst)
            .map_err(|e| err(&e))?;
    }
    Ok(dst.into_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encode::encode_png_lossless;

    #[test]
    fn thumbnail_from_rgba_matches_make_thumbnail() {
        let (w, h) = (400u32, 200u32);
        let data: Vec<u8> = (0..w * h)
            .flat_map(|i| [(i % 251) as u8, 80, 160, (i % 7) as u8 * 30 + 75])
            .collect();
        let png = encode_png_lossless(
            RgbaView {
                width: w,
                height: h,
                data: &data,
            },
            None,
        )
        .unwrap();
        let a = make_thumbnail(&png, 320).unwrap();
        let d = Decoded {
            width: w,
            height: h,
            rgba: data,
        };
        let b = thumbnail_from_rgba(d, true, 320).unwrap();
        assert_eq!((b.width, b.height), (320, 160));
        assert_eq!(a.webp, b.webp);
        let d = Decoded {
            width: 4,
            height: 4,
            rgba: vec![0; 64],
        };
        assert!(matches!(
            thumbnail_from_rgba(d, false, 0),
            Err(ImagingError::InvalidMaxEdge)
        ));
    }

    use crate::testkit;

    fn rgba_of(bytes: &[u8]) -> Decoded {
        decode_rgba(bytes, u64::MAX).unwrap()
    }
    fn px(d: &Decoded, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * d.width + x) * 4) as usize;
        d.rgba[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn tga_variants_decode() {
        // 24 位：B G R
        let d = rgba_of(&testkit::tga(
            4,
            2,
            2,
            24,
            0,
            true,
            &[
                10, 20, 30, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            ],
        ));
        assert_eq!((d.width, d.height), (4, 2));
        assert_eq!(px(&d, 0, 0), [30, 20, 10, 255]);
        // 32 位带透明：B G R A
        let mut p = vec![0u8; 32];
        p[..4].copy_from_slice(&[1, 2, 3, 128]);
        let d = rgba_of(&testkit::tga(4, 2, 2, 32, 8, true, &p));
        assert_eq!(px(&d, 0, 0), [3, 2, 1, 128]);
        // 8 位灰度
        let mut p = vec![0u8; 8];
        p[0] = 77;
        let d = rgba_of(&testkit::tga(4, 2, 3, 8, 0, true, &p));
        assert_eq!(px(&d, 0, 0), [77, 77, 77, 255]);
        // 8 位调色板：索引 5 → B=5 G=6 R=7
        let mut p = vec![0u8; 8];
        p[0] = 5;
        let d = rgba_of(&testkit::tga(4, 2, 1, 8, 0, true, &p));
        assert_eq!(px(&d, 0, 0), [7, 6, 5, 255]);
        // RLE 24 位
        let mut p = vec![0u8; 24];
        p[..3].copy_from_slice(&[10, 20, 30]);
        let d = rgba_of(&testkit::tga(4, 2, 10, 24, 0, true, &p));
        assert_eq!((d.width, d.height), (4, 2));
        assert_eq!(px(&d, 0, 0), [30, 20, 10, 255]);
    }

    #[test]
    fn tga_bottom_up_is_flipped() {
        let mut p = vec![0u8; 24];
        p[..3].copy_from_slice(&[10, 20, 30]);
        let d = rgba_of(&testkit::tga(4, 2, 2, 24, 0, false, &p));
        assert_eq!(px(&d, 0, 1), [30, 20, 10, 255]);
        assert_eq!(px(&d, 0, 0), [0, 0, 0, 255]);
    }

    #[test]
    fn tga16_alpha_bit() {
        for image_type in [2u8, 10] {
            // 像素 0x7C00（透明位 0）与 0xFC00（透明位 1），小端存储
            let mut p = Vec::new();
            for k in 0..8 {
                let v: u16 = if k == 0 {
                    0x7C00
                } else if k == 1 {
                    0xFC00
                } else {
                    0
                };
                p.extend_from_slice(&v.to_le_bytes());
            }
            let d = rgba_of(&testkit::tga(4, 2, image_type, 16, 1, true, &p));
            assert_eq!(px(&d, 0, 0)[3], 0, "type {image_type}");
            assert_eq!(px(&d, 1, 0)[3], 255, "type {image_type}");
            // 底朝上：同样的字节出现在最后一行
            let d = rgba_of(&testkit::tga(4, 2, image_type, 16, 1, false, &p));
            assert_eq!(px(&d, 0, 1)[3], 0);
            assert_eq!(px(&d, 1, 1)[3], 255);
            // 没有透明位：全不透明
            let d = rgba_of(&testkit::tga(4, 2, image_type, 16, 0, true, &p));
            assert_eq!(px(&d, 0, 0)[3], 255);
            assert_eq!(px(&d, 1, 0)[3], 255);
        }
    }

    #[test]
    fn tga_huge_dims_small_file_fails_fast() {
        let mut v = testkit::tga(1, 1, 2, 24, 0, true, &[0, 0, 0]);
        v[12..14].copy_from_slice(&60000u16.to_le_bytes());
        v[14..16].copy_from_slice(&60000u16.to_le_bytes());
        v.resize(40, 0);
        let t = std::time::Instant::now();
        assert!(decode_rgba(&v, u64::MAX).is_err());
        assert!(make_thumbnail(&v, 256).is_err());
        assert!(t.elapsed() < std::time::Duration::from_millis(50));
    }

    #[test]
    fn tiff_variants_decode() {
        let d = rgba_of(&testkit::tiff_rgb16(4, 2, None));
        assert_eq!(px(&d, 0, 0), [255, 255, 255, 255]);
        let d = rgba_of(&testkit::tiff_cmyk8(4, 2));
        assert_eq!(px(&d, 0, 0), [255, 255, 255, 255]);
        let d = rgba_of(&testkit::tiff_multipage(4, 2, 2));
        assert_eq!(px(&d, 0, 0), [255, 0, 0, 255]);
    }

    #[test]
    fn tiff_orientation_applied() {
        let d = rgba_of(&testkit::tiff_rgb16(4, 2, Some(6)));
        assert_eq!((d.width, d.height), (2, 4));
    }

    #[test]
    fn truncated_tga_tiff_is_error() {
        let mut p = vec![0u8; 24];
        p[..3].copy_from_slice(&[10, 20, 30]);
        let tga = testkit::tga(4, 2, 2, 24, 0, true, &p);
        let tiff = testkit::tiff_rgb16(16, 16, None);
        for b in [tga, tiff] {
            let cut = &b[..b.len() * 3 / 4];
            assert!(decode_rgba(cut, u64::MAX).is_err());
        }
    }

    #[test]
    fn non_rgb_icc_dropped() {
        let icc = |sig: &[u8; 4]| {
            let mut v = vec![0u8; 128];
            v[16..20].copy_from_slice(sig);
            v
        };
        assert_eq!(rgb_icc_only(Some(icc(b"GRAY"))), None);
        assert_eq!(rgb_icc_only(Some(icc(b"CMYK"))), None);
        assert_eq!(rgb_icc_only(Some(icc(b"RGB "))), Some(icc(b"RGB ")));
        assert_eq!(rgb_icc_only(Some(vec![1, 2, 3])), None);
        assert_eq!(rgb_icc_only(None), None);
    }
}
