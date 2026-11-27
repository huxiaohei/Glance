//! TGA 没有签名，只能靠 18 字节文件头的逐项校验来认。

use image::RgbaImage;

use crate::error::ImagingError;

/// 文件头是否像 TGA。规则见设计 §4.1；文件尾的 `TRUEVISION-XFILE.` 不参与判断。
pub(crate) fn looks_like_tga(head: &[u8]) -> bool {
    if head.len() < 18 {
        return false;
    }
    let map_type = head[1];
    let img_type = head[2];
    let map_depth = head[7];
    let width = u16::from_le_bytes([head[12], head[13]]);
    let height = u16::from_le_bytes([head[14], head[15]]);
    let depth = head[16];
    let desc = head[17];
    if map_type > 1 {
        return false;
    }
    // 图像类型与调色板类型、位深的搭配
    let depth_ok = match (img_type, map_type) {
        (1 | 9, 1) => matches!(depth, 8 | 16),
        (2 | 10, 0) => matches!(depth, 15 | 16 | 24 | 32),
        (3 | 11, 0) => matches!(depth, 8 | 16),
        _ => false,
    };
    if !depth_ok {
        return false;
    }
    if map_type == 1 && !matches!(map_depth, 15 | 16 | 24 | 32) {
        return false;
    }
    if width == 0 || height == 0 {
        return false;
    }
    // 描述字节：低 4 位是透明位数，最高两位保留为 0
    desc >> 6 == 0 && (desc & 0x0F) <= depth
}

/// TGA 文件头里的详情。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TgaHead {
    pub width: u32,
    pub height: u32,
    /// "RGB" "RGBA" "Gray" "GrayA" "Indexed"。
    pub color: &'static str,
    /// 每个颜色分量的位数（调色板图为索引位数）：24 / 32 位为 8，15 / 16 位 RGB 为 5。
    pub depth: u8,
    /// 描述字节的透明位数大于 0。
    pub has_alpha: bool,
}

/// 读 18 字节文件头。调用方应已用 [`looks_like_tga`] 认过格式；这里不再校验。
pub fn head(h: &[u8; 18]) -> TgaHead {
    let depth = h[16];
    let alpha_bits = h[17] & 0x0F;
    let has_alpha = alpha_bits > 0;
    let (color, bits) = match h[2] {
        1 | 9 => ("Indexed", depth),
        3 | 11 => (
            if has_alpha { "GrayA" } else { "Gray" },
            depth - alpha_bits.min(depth),
        ),
        _ => (
            if has_alpha { "RGBA" } else { "RGB" },
            if depth <= 16 { 5 } else { 8 },
        ),
    };
    TgaHead {
        width: u32::from(u16::from_le_bytes([h[12], h[13]])),
        height: u32::from(u16::from_le_bytes([h[14], h[15]])),
        color,
        depth: bits,
        has_alpha,
    }
}

/// 解码前的粗检：按头部宽高算出像素数据至少要多少字节（未压缩按每像素字节数，RLE 按每包最多 128 像素），
/// 文件比这还短就直接报错，免得按头部声明的大尺寸去分配内存。
pub(crate) fn check_size_plausible(bytes: &[u8]) -> Result<(), ImagingError> {
    if bytes.len() < 18 {
        return Err(ImagingError::Decode("TGA 文件头不完整".into()));
    }
    let w = u64::from(u16::from_le_bytes([bytes[12], bytes[13]]));
    let h = u64::from(u16::from_le_bytes([bytes[14], bytes[15]]));
    let bpp = u64::from(bytes[16]).div_ceil(8);
    let pixels = w * h;
    let need = if bytes[2] >= 9 {
        pixels.div_ceil(128) * (1 + bpp)
    } else {
        pixels * bpp
    };
    if (bytes.len() as u64) < 18 + need {
        return Err(ImagingError::Decode("TGA 数据被截断".into()));
    }
    Ok(())
}

/// 16 位、透明位数为 1 的 TGA：`image` 把透明位丢了，这里从原始像素里补回（透明位为 0 即全透明）。
/// 自己按头部的存储方向与 RLE 走一遍原始像素，只取每个像素最高位；循环受输入字节数约束。
/// 其他类型的 TGA 不动。
pub(crate) fn fix_alpha16(bytes: &[u8], img: &mut RgbaImage) -> Result<(), ImagingError> {
    let bad = || ImagingError::Decode("TGA 数据被截断".into());
    if bytes.len() < 18 {
        return Err(bad());
    }
    let (id_len, map_type, img_type) = (usize::from(bytes[0]), bytes[1], bytes[2]);
    let depth = bytes[16];
    let desc = bytes[17];
    if depth != 16 || desc & 0x0F != 1 || !matches!(img_type, 2 | 10) {
        return Ok(());
    }
    let (w, h) = (img.width() as usize, img.height() as usize);
    if w != usize::from(u16::from_le_bytes([bytes[12], bytes[13]]))
        || h != usize::from(u16::from_le_bytes([bytes[14], bytes[15]]))
    {
        return Err(ImagingError::Decode("TGA 尺寸不一致".into()));
    }
    let mut pos = 18 + id_len;
    if map_type == 1 {
        let n = usize::from(u16::from_le_bytes([bytes[5], bytes[6]]));
        pos += n * usize::from(bytes[7]).div_ceil(8);
    }
    let top_down = desc & 0x20 != 0;
    let right_to_left = desc & 0x10 != 0;
    let total = w * h;
    let mut set = |k: usize, bit: bool| {
        let (row, col) = (k / w, k % w);
        let y = if top_down { row } else { h - 1 - row };
        let x = if right_to_left { w - 1 - col } else { col };
        img.get_pixel_mut(x as u32, y as u32).0[3] = if bit { 255 } else { 0 };
    };
    let mut k = 0usize;
    if img_type == 2 {
        while k < total {
            let hi = *bytes.get(pos + 1).ok_or_else(bad)?;
            set(k, hi & 0x80 != 0);
            pos += 2;
            k += 1;
        }
    } else {
        while k < total {
            let head = *bytes.get(pos).ok_or_else(bad)?;
            pos += 1;
            let count = usize::from(head & 0x7F) + 1;
            if head & 0x80 != 0 {
                let hi = *bytes.get(pos + 1).ok_or_else(bad)?;
                pos += 2;
                for _ in 0..count.min(total - k) {
                    set(k, hi & 0x80 != 0);
                    k += 1;
                }
            } else {
                for _ in 0..count.min(total - k) {
                    let hi = *bytes.get(pos + 1).ok_or_else(bad)?;
                    pos += 2;
                    set(k, hi & 0x80 != 0);
                    k += 1;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hdr(img_type: u8, depth: u8, desc: u8) -> [u8; 18] {
        let mut h = [0u8; 18];
        h[1] = u8::from(matches!(img_type, 1 | 9));
        h[2] = img_type;
        h[12..14].copy_from_slice(&300u16.to_le_bytes());
        h[14..16].copy_from_slice(&200u16.to_le_bytes());
        h[16] = depth;
        h[17] = desc;
        h
    }

    #[test]
    fn head_reads_size_color_depth_alpha() {
        let cases = [
            (2, 24, 0x00, "RGB", 8, false),
            (10, 32, 0x28, "RGBA", 8, true),
            (2, 32, 0x00, "RGB", 8, false),
            (2, 16, 0x01, "RGBA", 5, true),
            (2, 15, 0x00, "RGB", 5, false),
            (3, 8, 0x00, "Gray", 8, false),
            (11, 16, 0x08, "GrayA", 8, true),
            (1, 8, 0x20, "Indexed", 8, false),
        ];
        for (t, depth, desc, color, bits, alpha) in cases {
            let got = head(&hdr(t, depth, desc));
            assert_eq!(
                got,
                TgaHead {
                    width: 300,
                    height: 200,
                    color,
                    depth: bits,
                    has_alpha: alpha,
                },
                "type {t} depth {depth}"
            );
        }
    }
}
