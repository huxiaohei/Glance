//! 测试用的 TGA / TIFF 样本构造。其他 crate 的测试通过特性 `testkit` 使用。

use std::io::Cursor;

use tiff::encoder::{TiffEncoder, colortype};
use tiff::tags::Tag;

/// 拼一个 TGA 文件。`pixels` 是按文件里的存储顺序排好的原始像素字节（每像素 depth/8 向上取整字节，
/// 调色板图为索引）；`top_down` 为真时描述字节置“自上而下”位。
/// 类型 1 / 9 附带 256 项 24 位调色板：第 i 项的 B、G、R 依次是 i、i+1、i+2（回绕）。
/// RLE 类型（9、10、11）由本函数按“每像素一个原始包”编码。
pub fn tga(
    w: u16,
    h: u16,
    image_type: u8,
    depth: u8,
    alpha_bits: u8,
    top_down: bool,
    pixels: &[u8],
) -> Vec<u8> {
    let paletted = matches!(image_type, 1 | 9);
    let rle = image_type >= 9;
    let mut v = vec![0u8; 18];
    v[1] = u8::from(paletted);
    v[2] = image_type;
    if paletted {
        v[5..7].copy_from_slice(&256u16.to_le_bytes());
        v[7] = 24;
    }
    v[12..14].copy_from_slice(&w.to_le_bytes());
    v[14..16].copy_from_slice(&h.to_le_bytes());
    v[16] = depth;
    v[17] = alpha_bits | if top_down { 0x20 } else { 0 };
    if paletted {
        for i in 0..=255u8 {
            v.extend_from_slice(&[i, i.wrapping_add(1), i.wrapping_add(2)]);
        }
    }
    if rle {
        let bpp = usize::from(depth).div_ceil(8);
        for px in pixels.chunks(bpp) {
            v.push(0);
            v.extend_from_slice(px);
        }
    } else {
        v.extend_from_slice(pixels);
    }
    v
}

/// 16 位 RGB 的 TIFF：每个样本 0xFFFF；可带方向标签。
pub fn tiff_rgb16(w: u32, h: u32, orientation: Option<u16>) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    let mut enc = TiffEncoder::new(&mut out).unwrap();
    let mut img = enc.new_image::<colortype::RGB16>(w, h).unwrap();
    if let Some(o) = orientation {
        img.encoder().write_tag(Tag::Orientation, o).unwrap();
    }
    let data = vec![0xFFFFu16; (w * h * 3) as usize];
    img.write_data(&data).unwrap();
    out.into_inner()
}

/// 8 位 CMYK 的 TIFF：每个样本 0，即纯白。
pub fn tiff_cmyk8(w: u32, h: u32) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    let mut enc = TiffEncoder::new(&mut out).unwrap();
    let data = vec![0u8; (w * h * 4) as usize];
    enc.write_image::<colortype::CMYK8>(w, h, &data).unwrap();
    out.into_inner()
}

/// 多页 TIFF：第一页纯红，其余页纯绿。
pub fn tiff_multipage(w: u32, h: u32, pages: usize) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    let mut enc = TiffEncoder::new(&mut out).unwrap();
    for p in 0..pages {
        let px: [u8; 3] = if p == 0 { [255, 0, 0] } else { [0, 255, 0] };
        let data: Vec<u8> = (0..w * h).flat_map(|_| px).collect();
        enc.write_image::<colortype::RGB8>(w, h, &data).unwrap();
    }
    out.into_inner()
}
