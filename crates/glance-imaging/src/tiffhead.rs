//! TIFF 的详情：只读第一页的 IFD，不解码像素。

use std::io::{Read, Seek, SeekFrom};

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
    let bits = first_bits(d.find_tag_unsigned_vec::<u16>(Tag::BitsPerSample));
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

/// `BitsPerSample` 的第一项：缺项按 1（TIFF 的缺省值），读出错或为空 → None。
fn first_bits(found: tiff::TiffResult<Option<Vec<u16>>>) -> Option<u16> {
    match found {
        Ok(None) => Some(1),
        Ok(Some(v)) => v.first().copied(),
        Err(_) => None,
    }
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

/// TIFF 是否多页：读第一个 IFD 的条目数，跳到其后的“下一个 IFD 偏移”字段，非 0 即多页；
/// 偏移指向文件之外也算单页（不跟进后续 IFD）。从读源开头读起，支持 BigTIFF。
/// 不是 TIFF、文件头或第一个 IFD 读不出（含条目数大到超出文件）返回 None。
pub fn tiff_multi_page<R: Read + Seek>(r: &mut R) -> Option<bool> {
    let len = r.seek(SeekFrom::End(0)).ok()?;
    r.seek(SeekFrom::Start(0)).ok()?;
    let le = match &read_uint(r, 2, true)?.to_le_bytes()[..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    // (偏移字节数, 条目数字节数, 每项字节数)
    let (off, cnt, entry) = match read_uint(r, 2, le)? {
        42 => (4, 2, 12),
        // BigTIFF：其后是偏移字节数（2 字节，须为 8）与保留的 2 字节 0
        43 if read_uint(r, 2, le)? == 8 && read_uint(r, 2, le)? == 0 => (8, 8, 20),
        _ => return None,
    };
    let ifd = read_uint(r, off, le)?;
    r.seek(SeekFrom::Start(ifd)).ok()?;
    let n = read_uint(r, cnt, le)?;
    let field = ifd
        .checked_add(cnt as u64)?
        .checked_add(n.checked_mul(entry)?)?;
    if field.checked_add(off as u64)? > len {
        return None;
    }
    r.seek(SeekFrom::Start(field)).ok()?;
    let next = read_uint(r, off, le)?;
    Some(next != 0 && next.checked_add(cnt as u64).is_some_and(|end| end <= len))
}

/// 读 n（≤ 8）字节的无符号整数。
fn read_uint(r: &mut impl Read, n: usize, le: bool) -> Option<u64> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b[..n]).ok()?;
    let b = &b[..n];
    Some(if le {
        b.iter().rev().fold(0, |v, &x| (v << 8) | u64::from(x))
    } else {
        b.iter().fold(0, |v, &x| (v << 8) | u64::from(x))
    })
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

    /// 手拼一页（一项）的 TIFF：经典或 BigTIFF、大小端；IFD 末尾的“下一个 IFD 偏移”为 next，
    /// 文件末尾补 pad 个零字节。
    fn one_ifd(big: bool, le: bool, next: u64, pad: usize) -> Vec<u8> {
        let put = |v: &mut Vec<u8>, x: u64, n: usize| {
            let b = x.to_le_bytes();
            if le {
                v.extend(&b[..n]);
            } else {
                v.extend(b[..n].iter().rev());
            }
        };
        let mut v = if le { b"II".to_vec() } else { b"MM".to_vec() };
        if big {
            put(&mut v, 43, 2);
            put(&mut v, 8, 2);
            put(&mut v, 0, 2);
            put(&mut v, 16, 8);
            put(&mut v, 1, 8);
            v.extend([0u8; 20]);
            put(&mut v, next, 8);
        } else {
            put(&mut v, 42, 2);
            put(&mut v, 8, 4);
            put(&mut v, 1, 2);
            v.extend([0u8; 12]);
            put(&mut v, next, 4);
        }
        v.extend(vec![0u8; pad]);
        v
    }

    #[test]
    fn multi_page_flag() {
        let mp = |b: Vec<u8>| tiff_multi_page(&mut Cursor::new(b));
        assert_eq!(mp(crate::testkit::tiff_multipage(2, 2, 1)), Some(false));
        assert_eq!(mp(crate::testkit::tiff_multipage(2, 2, 2)), Some(true));
        for big in [false, true] {
            for le in [true, false] {
                let case = format!("big {big} le {le}");
                assert_eq!(mp(one_ifd(big, le, 0, 64)), Some(false), "{case}");
                assert_eq!(mp(one_ifd(big, le, 40, 64)), Some(true), "{case}");
                // 下一个 IFD 偏移指向文件之外：单页
                assert_eq!(mp(one_ifd(big, le, 1 << 30, 64)), Some(false), "{case}");
                // 字段被截掉：读不出
                let full = one_ifd(big, le, 40, 0);
                assert_eq!(mp(full[..full.len() - 2].to_vec()), None, "{case}");
            }
        }
        // BigTIFF 的偏移字节数不是 8、保留字段不是 0：不认
        let mut bad = one_ifd(true, false, 40, 64);
        bad[5] = 4;
        assert_eq!(mp(bad), None);
        let mut bad = one_ifd(true, false, 40, 64);
        bad[7] = 1;
        assert_eq!(mp(bad), None);
        assert_eq!(mp(b"not a tiff".to_vec()), None);
        // 条目数很大、文件很小：立即失败
        let mut huge = b"II*\0\x08\0\0\0".to_vec();
        huge.extend(0xFFFFu16.to_le_bytes());
        assert_eq!(mp(huge), None);
    }

    #[test]
    fn unreadable_bits_per_sample_is_none() {
        // 读出错 → None；缺项才按 1。（`Decoder::new` 自己也校验这一项，经 `read` 造不出读错，
        // 所以直接测换算。）
        let err = || Err(tiff::TiffError::LimitsExceeded);
        assert_eq!(first_bits(err()), None);
        assert_eq!(first_bits(Ok(None)), Some(1));
        assert_eq!(first_bits(Ok(Some(vec![16, 16, 16]))), Some(16));
        assert_eq!(first_bits(Ok(Some(vec![]))), None);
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
