//! 按内容认出收来的图片格式，决定写盘的字节与扩展名（不信网址、不信 Content-Type）。

use glance_imaging::raster::{RasterKind, guess_raster};
use glance_imaging::{RgbaView, encode_png_fast, heif, svg};

use super::proto::ErrCode;
use crate::system::CLIPBOARD_MAX_PIXELS;

/// 返回要写的字节与扩展名（不带点）。ICO 解码后改存 PNG；TGA 没有签名，不认。
pub fn prepare(bytes: Vec<u8>) -> Result<(Vec<u8>, &'static str), ErrCode> {
    if bytes.is_empty() {
        return Err(ErrCode::Empty);
    }
    if let Some(kind) = heif::sniff(&bytes) {
        let ext = match kind {
            heif::HeifKind::Avif => "avif",
            _ => "heic",
        };
        return Ok((bytes, ext));
    }
    if svg::is_svg_text(&bytes) {
        return Ok((bytes, "svg"));
    }
    if bytes.starts_with(b"8BPS") {
        return Ok((bytes, "psd"));
    }
    let ext = match guess_raster(&bytes) {
        Some(RasterKind::Png) => "png",
        Some(RasterKind::Jpeg) => "jpg",
        Some(RasterKind::WebP) => "webp",
        Some(RasterKind::Gif) => "gif",
        Some(RasterKind::Bmp) => "bmp",
        Some(RasterKind::Tiff) => "tif",
        Some(RasterKind::Ico) => return ico_to_png(&bytes),
        None => return Err(ErrCode::Unsupported),
    };
    Ok((bytes, ext))
}

fn ico_to_png(bytes: &[u8]) -> Result<(Vec<u8>, &'static str), ErrCode> {
    let d = glance_imaging::decode_rgba(bytes, CLIPBOARD_MAX_PIXELS).map_err(|e| match e {
        glance_imaging::ImagingError::TooLarge => ErrCode::TooLarge,
        _ => ErrCode::Unsupported,
    })?;
    let png = encode_png_fast(RgbaView {
        width: d.width,
        height: d.height,
        data: &d.rgba,
    })
    .map_err(|_| ErrCode::Unsupported)?;
    Ok((png, "png"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use glance_imaging::heif::testkit::ftyp;

    fn rgba(w: u32, h: u32) -> Vec<u8> {
        (0..w * h)
            .flat_map(|i| {
                [
                    (i as u8).wrapping_mul(40),
                    100,
                    200,
                    if i == 0 { 0 } else { 255 },
                ]
            })
            .collect()
    }
    fn view(d: &[u8], w: u32, h: u32) -> RgbaView<'_> {
        RgbaView {
            width: w,
            height: h,
            data: d,
        }
    }

    #[test]
    fn png_kept_as_is() {
        let d = rgba(2, 2);
        let png = encode_png_fast(view(&d, 2, 2)).unwrap();
        assert_eq!(prepare(png.clone()).unwrap(), (png, "png"));
    }

    #[test]
    fn jpeg_named_png_becomes_jpg() {
        let d = rgba(8, 8);
        let jpg = glance_imaging::encode_jpeg(view(&d, 8, 8), 80, [255; 3], None, None).unwrap();
        assert_eq!(prepare(jpg).unwrap().1, "jpg");
    }

    #[test]
    fn webp_detected() {
        let d = rgba(8, 8);
        let w = glance_imaging::encode_webp(view(&d, 8, 8), 80, None, None).unwrap();
        assert_eq!(prepare(w).unwrap().1, "webp");
    }

    #[test]
    fn ico_converted_to_png() {
        // ICO 目录 + 一张内嵌 PNG（16×16，左上角全透明）
        let d = rgba(16, 16);
        let png = encode_png_fast(view(&d, 16, 16)).unwrap();
        let mut ico = vec![0, 0, 1, 0, 1, 0, 16, 16, 0, 0, 1, 0, 32, 0];
        ico.extend((png.len() as u32).to_le_bytes());
        ico.extend(22u32.to_le_bytes());
        ico.extend(&png);
        let (out, ext) = prepare(ico).unwrap();
        assert_eq!(ext, "png");
        assert!(out.starts_with(b"\x89PNG\r\n\x1a\n"));
        let back = glance_imaging::decode_rgba(&out, 1 << 20).unwrap();
        assert_eq!((back.width, back.height), (16, 16));
        assert_eq!(back.rgba[3], 0);
        assert_eq!(back.rgba[7], 255);
    }

    #[test]
    fn svg_text_detected() {
        let s = b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1\" height=\"1\"/>".to_vec();
        assert_eq!(prepare(s).unwrap().1, "svg");
    }

    #[test]
    fn heic_and_avif_detected() {
        assert_eq!(prepare(ftyp(b"heic", &[])).unwrap().1, "heic");
        assert_eq!(prepare(ftyp(b"avif", &[])).unwrap().1, "avif");
    }

    #[test]
    fn psd_detected() {
        assert_eq!(prepare(b"8BPS\x00\x01rest".to_vec()).unwrap().1, "psd");
    }

    #[test]
    fn random_bytes_unsupported() {
        assert_eq!(
            prepare(vec![1, 2, 3, 4, 5, 6, 7, 8, 9]),
            Err(ErrCode::Unsupported)
        );
    }

    #[test]
    fn empty() {
        assert_eq!(prepare(vec![]), Err(ErrCode::Empty));
    }

    #[test]
    fn broken_ico_unsupported() {
        assert_eq!(
            prepare(vec![0, 0, 1, 0, 1, 0, 16, 16, 0, 0]),
            Err(ErrCode::Unsupported)
        );
    }
}
