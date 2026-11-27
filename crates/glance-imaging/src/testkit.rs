//! 测试用的 TGA / TIFF / PSD 样本构造。其他 crate 的测试通过特性 `testkit` 使用。

use std::io::Cursor;

use tiff::encoder::{TiffEncoder, colortype};
use tiff::tags::Tag;

use crate::psd::PsdMode;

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

/// PSD 样本的参数。`pixels` 按平面顺序排：每个通道 `w*h*字节数`（16 位、32 位按大端），通道依次排列。
/// `layer_bytes` 是图层段里填充的零字节数。调色板图带 256 项色表：第 i 项 R=i、G=255-i、B=i/2。
/// 双色调带 32 字节（全零）的色彩模式数据。`merged` 为假时写版本信息资源（0x0421）的
/// `hasRealMergedData = 0`；为真时写 1。`transparent` 为真时图层数写 -1，否则 0。
pub struct PsdSpec {
    pub w: u32,
    pub h: u32,
    pub mode: PsdMode,
    pub depth: u16,
    pub channels: u16,
    pub rle: bool,
    pub merged: bool,
    pub transparent: bool,
    pub icc: Option<Vec<u8>>,
    pub layer_bytes: u64,
    pub pixels: Vec<u8>,
}

/// 拼一个 PSD 文件（版本 1）。RLE 时按真 PackBits 编码（长度 ≥ 3 的连续相同字节用重复包）。
pub fn psd(spec: PsdSpec) -> Vec<u8> {
    let mode_code: u16 = match spec.mode {
        PsdMode::Bitmap => 0,
        PsdMode::Gray => 1,
        PsdMode::Indexed => 2,
        PsdMode::Rgb => 3,
        PsdMode::Cmyk => 4,
        PsdMode::Multichannel => 7,
        PsdMode::Duotone => 8,
        PsdMode::Lab => 9,
    };
    let mut v = Vec::new();
    v.extend_from_slice(b"8BPS");
    v.extend_from_slice(&1u16.to_be_bytes());
    v.extend_from_slice(&[0; 6]);
    v.extend_from_slice(&spec.channels.to_be_bytes());
    v.extend_from_slice(&spec.h.to_be_bytes());
    v.extend_from_slice(&spec.w.to_be_bytes());
    v.extend_from_slice(&spec.depth.to_be_bytes());
    v.extend_from_slice(&mode_code.to_be_bytes());
    // 色彩模式数据
    let cmd: Vec<u8> = match spec.mode {
        PsdMode::Indexed => {
            let mut p = Vec::with_capacity(768);
            p.extend(0..=255u8);
            p.extend((0..=255u8).map(|i| 255 - i));
            p.extend((0..=255u8).map(|i| i / 2));
            p
        }
        PsdMode::Duotone => vec![0; 32],
        PsdMode::Bitmap
        | PsdMode::Gray
        | PsdMode::Rgb
        | PsdMode::Cmyk
        | PsdMode::Multichannel
        | PsdMode::Lab => Vec::new(),
    };
    v.extend_from_slice(&(cmd.len() as u32).to_be_bytes());
    v.extend_from_slice(&cmd);
    // 图像资源段
    let mut res = Vec::new();
    let mut block = |id: u16, data: &[u8]| {
        res.extend_from_slice(b"8BIM");
        res.extend_from_slice(&id.to_be_bytes());
        res.extend_from_slice(&[0, 0]); // 空的 Pascal 名字，补齐到偶数
        res.extend_from_slice(&(data.len() as u32).to_be_bytes());
        res.extend_from_slice(data);
        if data.len() % 2 == 1 {
            res.push(0);
        }
    };
    block(0x03ED, &[0; 16]); // 分辨率信息：解码时应被忽略
    if let Some(icc) = &spec.icc {
        block(0x040F, icc);
    }
    let mut ver = Vec::new();
    ver.extend_from_slice(&1u32.to_be_bytes());
    ver.push(u8::from(spec.merged));
    ver.extend_from_slice(&0u32.to_be_bytes()); // 写入者名（空的 Unicode 字符串）
    ver.extend_from_slice(&0u32.to_be_bytes()); // 读取者名
    ver.extend_from_slice(&1u32.to_be_bytes()); // 文件版本
    block(0x0421, &ver);
    v.extend_from_slice(&(res.len() as u32).to_be_bytes());
    v.extend_from_slice(&res);
    // 图层与蒙版段：图层信息长度、图层数，再填零
    let layer_info_len = 2 + spec.layer_bytes;
    v.extend_from_slice(&((4 + layer_info_len) as u32).to_be_bytes());
    v.extend_from_slice(&(layer_info_len as u32).to_be_bytes());
    v.extend_from_slice(&(if spec.transparent { -1i16 } else { 0 }).to_be_bytes());
    v.resize(v.len() + spec.layer_bytes as usize, 0);
    // 合成图
    v.extend_from_slice(&u16::from(spec.rle).to_be_bytes());
    if spec.rle {
        let row_len = (spec.w as usize * usize::from(spec.depth)).div_ceil(8);
        let rows: Vec<Vec<u8>> = spec.pixels.chunks(row_len).map(packbits).collect();
        for r in &rows {
            v.extend_from_slice(&(r.len() as u16).to_be_bytes());
        }
        for r in &rows {
            v.extend_from_slice(r);
        }
    } else {
        v.extend_from_slice(&spec.pixels);
    }
    v
}

/// PackBits 编码一行。
pub fn packbits(row: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    let mut lit_start = 0;
    let flush = |out: &mut Vec<u8>, lit: &[u8]| {
        for c in lit.chunks(128) {
            out.push((c.len() - 1) as u8);
            out.extend_from_slice(c);
        }
    };
    while i < row.len() {
        let mut run = 1;
        while i + run < row.len() && row[i + run] == row[i] && run < 128 {
            run += 1;
        }
        if run >= 3 {
            flush(&mut out, &row[lit_start..i]);
            out.push((1i16 - run as i16) as i8 as u8);
            out.push(row[i]);
            i += run;
            lit_start = i;
        } else {
            i += run;
        }
    }
    flush(&mut out, &row[lit_start..]);
    out
}
