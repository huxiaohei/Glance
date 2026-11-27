//! TIFF 的详情：只读第一页的 IFD，不解码像素。

use std::io::{Read, Seek};

use tiff::decoder::Decoder;
use tiff::decoder::ifd::Value;
use tiff::tags::Tag;

/// 第一页 IFD 里的信息。
#[derive(Debug, Clone, PartialEq)]
pub struct TiffHead {
    pub width: u32,
    pub height: u32,
    /// 方向标签，没有时为 1。
    pub orientation: u16,
    /// "RGB" "RGBA" "Gray" "GrayA" "CMYK" "Indexed"；其他光度解释为 None。
    pub color: Option<&'static str>,
    /// `BitsPerSample` 的第一项。
    pub bit_depth: Option<u8>,
    /// 每像素样本数多于颜色分量数（与 `image` 解码时把多出的样本当透明一致）。
    pub has_alpha: bool,
    /// `XResolution` / `YResolution`，按 `ResolutionUnit` 换算成每英寸；单位为“无”或缺项时为 None。
    pub dpi: Option<(f64, f64)>,
}

impl TiffHead {
    /// 按方向标签转正后的宽高：5 到 8 交换（与 `image` 的转正一致）。
    pub fn display_dims(&self) -> (u32, u32) {
        if (5..=8).contains(&self.orientation) {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        }
    }
}

/// 从读源开头读第一页的 IFD。读不出返回 None。
pub fn read<R: Read + Seek>(r: R) -> Option<TiffHead> {
    let mut d = Decoder::new(r).ok()?;
    let (width, height) = d.dimensions().ok()?;
    let photometric = d
        .find_tag_unsigned::<u16>(Tag::PhotometricInterpretation)
        .ok()
        .flatten();
    let bits = d
        .find_tag_unsigned_vec::<u16>(Tag::BitsPerSample)
        .ok()
        .flatten()
        .map_or(Some(1), |v| v.first().copied());
    let samples = d
        .find_tag_unsigned::<u16>(Tag::SamplesPerPixel)
        .ok()
        .flatten()
        .unwrap_or(1);
    // 颜色分量之外还有样本就算透明：`tiff` / `image` 解码时把多出的第一个样本当作透明度，
    // 不论有没有写 `ExtraSamples`。
    let base = match photometric {
        Some(2 | 6) => 3,
        Some(5) => 4,
        _ => 1,
    };
    let has_alpha = samples > base;
    let orientation = d
        .find_tag_unsigned::<u16>(Tag::Orientation)
        .ok()
        .flatten()
        .unwrap_or(1);
    let color = match photometric {
        Some(0 | 1) => Some(if has_alpha { "GrayA" } else { "Gray" }),
        Some(2 | 6) => Some(if has_alpha { "RGBA" } else { "RGB" }),
        Some(3) => Some("Indexed"),
        Some(5) => Some("CMYK"),
        _ => None,
    };
    let dpi = dpi(&mut d);
    Some(TiffHead {
        width,
        height,
        orientation,
        color,
        bit_depth: bits.and_then(|b| u8::try_from(b).ok()),
        has_alpha,
        dpi,
    })
}

/// 分辨率单位：1 为无单位（不算 DPI），2（缺省）为英寸，3 为厘米。
fn dpi<R: Read + Seek>(d: &mut Decoder<R>) -> Option<(f64, f64)> {
    let scale = match d
        .find_tag_unsigned::<u16>(Tag::ResolutionUnit)
        .ok()
        .flatten()
        .unwrap_or(2)
    {
        2 => 1.0,
        3 => 2.54,
        _ => return None,
    };
    let mut res = |tag| match d.find_tag(tag).ok().flatten()? {
        Value::Rational(n, den) if n > 0 && den > 0 => Some(f64::from(n) / f64::from(den) * scale),
        _ => None,
    };
    Some((res(Tag::XResolution)?, res(Tag::YResolution)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::time::{Duration, Instant};
    use tiff::encoder::{Rational, TiffEncoder, colortype};
    use tiff::tags::{ResolutionUnit, Tag};

    fn rgba8(w: u32, h: u32) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        let mut enc = TiffEncoder::new(&mut out).unwrap();
        let mut img = enc.new_image::<colortype::RGBA8>(w, h).unwrap();
        img.resolution(ResolutionUnit::Centimeter, Rational { n: 100, d: 1 });
        img.write_data(&vec![7u8; (w * h * 4) as usize]).unwrap();
        out.into_inner()
    }

    fn gray8(w: u32, h: u32) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        let mut enc = TiffEncoder::new(&mut out).unwrap();
        let mut img = enc.new_image::<colortype::Gray8>(w, h).unwrap();
        img.encoder().write_tag(Tag::Orientation, 6u16).unwrap();
        img.resolution(ResolutionUnit::None, Rational { n: 72, d: 1 });
        img.write_data(&vec![7u8; (w * h) as usize]).unwrap();
        out.into_inner()
    }

    #[test]
    fn reads_color_depth_alpha_dpi_orientation() {
        let h = read(Cursor::new(crate::testkit::tiff_rgb16(6, 5, Some(6)))).unwrap();
        assert_eq!((h.width, h.height, h.orientation), (6, 5, 6));
        assert_eq!(h.display_dims(), (5, 6));
        assert_eq!(
            (h.color, h.bit_depth, h.has_alpha),
            (Some("RGB"), Some(16), false)
        );

        let h = read(Cursor::new(crate::testkit::tiff_cmyk8(3, 2))).unwrap();
        assert_eq!(
            (h.color, h.bit_depth, h.has_alpha),
            (Some("CMYK"), Some(8), false)
        );
        assert_eq!(h.display_dims(), (3, 2));

        let h = read(Cursor::new(rgba8(4, 3))).unwrap();
        assert_eq!(
            (h.color, h.bit_depth, h.has_alpha),
            (Some("RGBA"), Some(8), true)
        );
        let (x, y) = h.dpi.unwrap();
        assert!((x - 254.0).abs() < 1e-9 && (y - 254.0).abs() < 1e-9);

        let h = read(Cursor::new(gray8(4, 3))).unwrap();
        assert_eq!(
            (h.color, h.bit_depth, h.has_alpha),
            (Some("Gray"), Some(8), false)
        );
        assert_eq!(h.dpi, None);
        assert_eq!(h.display_dims(), (3, 4));
    }

    #[test]
    fn garbage_and_truncated_are_none() {
        assert_eq!(read(Cursor::new(b"not a tiff".to_vec())), None);
        let full = crate::testkit::tiff_rgb16(6, 5, None);
        for cut in 0..full.len() {
            let _ = read(Cursor::new(full[..cut].to_vec()));
        }
        assert_eq!(read(Cursor::new(full[..8].to_vec())), None);
    }

    #[test]
    fn huge_counts_in_a_tiny_file_fail_fast() {
        // 第一页 IFD 声明 65535 项、各项数值个数极大，文件只有几十字节
        let mut b = b"II*\0\x08\0\0\0".to_vec();
        b.extend(0xFFFFu16.to_le_bytes());
        for tag in [256u16, 257, 258, 273, 279] {
            b.extend(tag.to_le_bytes());
            b.extend(4u16.to_le_bytes());
            b.extend(0x3FFF_FFFFu32.to_le_bytes());
            b.extend(8u32.to_le_bytes());
        }
        let t = Instant::now();
        assert_eq!(read(Cursor::new(b)), None);
        assert!(t.elapsed() < Duration::from_secs(1));
    }
}
