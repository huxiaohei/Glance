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

/// EXIF 里的有理数：分子、分母。
pub type Rat = (u32, u32);

/// GPS 子目录里要写哪些项；`None` 的项不写。
pub struct GpsSpec {
    pub lat: Option<[Rat; 3]>,
    pub lat_ref: Option<&'static str>,
    pub lon: Option<[Rat; 3]>,
    pub lon_ref: Option<&'static str>,
    pub alt: Option<Rat>,
    pub alt_ref: Option<u8>,
}

const NORTH_EAST_LAT: [Rat; 3] = [(31, 1), (13, 1), (49512, 1000)];
const NORTH_EAST_LON: [Rat; 3] = [(121, 1), (28, 1), (2532, 100)];

/// 样张：文件名（不带扩展名）与参数。
pub const GPS_SAMPLES: [(&str, GpsSpec); 6] = [
    (
        "north-east",
        GpsSpec {
            lat: Some(NORTH_EAST_LAT),
            lat_ref: Some("N"),
            lon: Some(NORTH_EAST_LON),
            lon_ref: Some("E"),
            alt: None,
            alt_ref: None,
        },
    ),
    (
        "south-west",
        GpsSpec {
            lat: Some([(33, 1), (51, 1), (2484, 100)]),
            lat_ref: Some("S"),
            lon: Some([(70, 1), (40, 1), (12, 1)]),
            lon_ref: Some("W"),
            alt: None,
            alt_ref: None,
        },
    ),
    (
        "altitude",
        GpsSpec {
            lat: Some(NORTH_EAST_LAT),
            lat_ref: Some("N"),
            lon: Some(NORTH_EAST_LON),
            lon_ref: Some("E"),
            alt: Some((124, 10)),
            alt_ref: Some(0),
        },
    ),
    (
        "below-sea",
        GpsSpec {
            lat: Some(NORTH_EAST_LAT),
            lat_ref: Some("N"),
            lon: Some(NORTH_EAST_LON),
            lon_ref: Some("E"),
            alt: Some((56, 10)),
            alt_ref: Some(1),
        },
    ),
    (
        "zero",
        GpsSpec {
            lat: Some([(0, 1), (0, 1), (0, 1)]),
            lat_ref: Some("N"),
            lon: Some([(0, 1), (0, 1), (0, 1)]),
            lon_ref: Some("E"),
            alt: None,
            alt_ref: None,
        },
    ),
    (
        "broken",
        GpsSpec {
            lat: Some([(31, 1), (13, 0), (49512, 1000)]),
            lat_ref: Some("N"),
            lon: Some(NORTH_EAST_LON),
            lon_ref: Some("E"),
            alt: None,
            alt_ref: None,
        },
    ),
];

/// 拼 EXIF 的 TIFF 结构（大端）：IFD0 只有 0x8825 指针，GPS 子目录按 `spec` 写存在的项。
/// 参考方向字符串写入时补 NUL。
pub fn gps_exif(spec: &GpsSpec) -> Vec<u8> {
    // (tag, type, count, 内联值或外部数据)
    enum Val {
        Inline([u8; 4]),
        Data(Vec<u8>),
    }
    let ascii = |s: &str| {
        let mut b = s.as_bytes().to_vec();
        b.push(0);
        if b.len() <= 4 {
            b.resize(4, 0);
            let mut a = [0u8; 4];
            a.copy_from_slice(&b);
            (2u16, (s.len() + 1) as u32, Val::Inline(a))
        } else {
            (2u16, b.len() as u32, Val::Data(b))
        }
    };
    let rats = |v: &[Rat]| {
        let mut b = Vec::new();
        for (n, d) in v {
            b.extend(n.to_be_bytes());
            b.extend(d.to_be_bytes());
        }
        (5u16, v.len() as u32, Val::Data(b))
    };
    let mut entries: Vec<(u16, (u16, u32, Val))> = Vec::new();
    if let Some(r) = spec.lat_ref {
        entries.push((1, ascii(r)));
    }
    if let Some(v) = &spec.lat {
        entries.push((2, rats(v)));
    }
    if let Some(r) = spec.lon_ref {
        entries.push((3, ascii(r)));
    }
    if let Some(v) = &spec.lon {
        entries.push((4, rats(v)));
    }
    if let Some(r) = spec.alt_ref {
        entries.push((5, (1u16, 1u32, Val::Inline([r, 0, 0, 0]))));
    }
    if let Some(a) = spec.alt {
        entries.push((6, rats(&[a])));
    }

    let gps_at = 26u32;
    let mut data_at = gps_at + 2 + 12 * entries.len() as u32 + 4;
    let mut out = Vec::new();
    out.extend_from_slice(b"MM\0*");
    out.extend(8u32.to_be_bytes());
    // IFD0：一项，GPS 指针
    out.extend(1u16.to_be_bytes());
    out.extend(0x8825u16.to_be_bytes());
    out.extend(4u16.to_be_bytes());
    out.extend(1u32.to_be_bytes());
    out.extend(gps_at.to_be_bytes());
    out.extend(0u32.to_be_bytes());
    // GPS IFD
    out.extend((entries.len() as u16).to_be_bytes());
    let mut tail = Vec::new();
    for (tag, (ty, count, val)) in entries {
        out.extend(tag.to_be_bytes());
        out.extend(ty.to_be_bytes());
        out.extend(count.to_be_bytes());
        match val {
            Val::Inline(b) => out.extend(b),
            Val::Data(b) => {
                out.extend(data_at.to_be_bytes());
                data_at += b.len() as u32;
                tail.extend(b);
            }
        }
    }
    out.extend(0u32.to_be_bytes());
    out.extend(tail);
    out
}

/// 按占比横向拼色块的 RGBA 像素（每块宽度四舍五入取累计边界，最后一块补满）。
pub fn color_blocks_rgba(w: u32, h: u32, blocks: &[([u8; 4], f32)]) -> Vec<u8> {
    let total: f32 = blocks.iter().map(|b| b.1).sum();
    let mut bounds = Vec::new();
    let mut acc = 0.0f32;
    for (_, s) in blocks {
        acc += s;
        bounds.push(((acc / total) * w as f32).round() as u32);
    }
    if let Some(last) = bounds.last_mut() {
        *last = w;
    }
    let mut row = Vec::with_capacity(w as usize * 4);
    for x in 0..w {
        let i = bounds
            .iter()
            .position(|b| x < *b)
            .unwrap_or(blocks.len() - 1);
        row.extend_from_slice(&blocks[i].0);
    }
    row.repeat(h as usize)
}

/// 按占比横向拼色块的 PNG 字节（校准样张用）。
pub fn color_blocks(w: u32, h: u32, blocks: &[([u8; 4], f32)]) -> Vec<u8> {
    let data = color_blocks_rgba(w, h, blocks);
    crate::encode::encode_png_fast(crate::encode::RgbaView {
        width: w,
        height: h,
        data: &data,
    })
    .unwrap()
}

/// 一张 8×8 的 JPEG，带紧跟 SOI 的 APP1 Exif 段。`tiff` 是 EXIF 的 TIFF 结构。
pub fn jpeg_with_exif(tiff: &[u8]) -> Vec<u8> {
    let px = vec![128u8; 8 * 8 * 4];
    let img = crate::encode::RgbaView {
        width: 8,
        height: 8,
        data: &px,
    };
    crate::encode::encode_jpeg(img, 80, [255, 255, 255], None, Some(tiff)).unwrap()
}

/// V1.2-C 相似图样张：20 张底图各配 5 个变体（JPG q80、缩一半、四边裁 5%、亮度 +8%、角上 10% 水印）
/// 外加 300 张干扰图。名字为 `bNN_orig.png`、`bNN_jpg.jpg`、`bNN_half.png`、`bNN_crop.png`、
/// `bNN_bright.png`、`bNN_mark.png` 与 `dNNN.png`；同一底图的名字以相同的 `bNN` 开头。
/// 图是确定性的低频纹理（同种子同字节），不依赖外部随机数库。
pub fn similar_set(seed: u64) -> Vec<(String, Vec<u8>)> {
    const W: u32 = 256;
    const H: u32 = 192;
    let png = |w: u32, h: u32, d: &[u8]| {
        crate::encode::encode_png_fast(crate::encode::RgbaView {
            width: w,
            height: h,
            data: d,
        })
        .unwrap()
    };
    let mut out = Vec::new();
    for i in 0..20u64 {
        let base = texture(seed ^ (i + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15), W, H);
        let name = |kind: &str| format!("b{i:02}_{kind}");
        out.push((name("orig.png"), png(W, H, &base)));
        let jpg = crate::encode::encode_jpeg(
            crate::encode::RgbaView {
                width: W,
                height: H,
                data: &base,
            },
            80,
            [255, 255, 255],
            None,
            None,
        )
        .unwrap();
        out.push((name("jpg.jpg"), jpg));
        let (hw, hh) = (W / 2, H / 2);
        let mut half = Vec::with_capacity((hw * hh * 4) as usize);
        for y in 0..hh {
            for x in 0..hw {
                for c in 0..4 {
                    let at = |dx: u32, dy: u32| {
                        u32::from(base[(((2 * y + dy) * W + 2 * x + dx) * 4 + c) as usize])
                    };
                    half.push(((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1)) / 4) as u8);
                }
            }
        }
        out.push((name("half.png"), png(hw, hh, &half)));
        let (mx, my) = (W * 5 / 100, H * 5 / 100);
        let (cw, ch) = (W - 2 * mx, H - 2 * my);
        let mut crop = Vec::with_capacity((cw * ch * 4) as usize);
        for y in 0..ch {
            let from = (((y + my) * W + mx) * 4) as usize;
            crop.extend_from_slice(&base[from..from + (cw * 4) as usize]);
        }
        out.push((name("crop.png"), png(cw, ch, &crop)));
        let mut bright = base.clone();
        for p in bright.chunks_exact_mut(4) {
            for c in &mut p[..3] {
                *c = (f32::from(*c) * 1.08).round().min(255.0) as u8;
            }
        }
        out.push((name("bright.png"), png(W, H, &bright)));
        let mut mark = base.clone();
        for y in (H - H / 10)..H {
            for x in (W - W / 10)..W {
                let v = if (x / 4 + y / 4) % 2 == 0 { 255 } else { 20 };
                mark[((y * W + x) * 4) as usize..][..4].copy_from_slice(&[v, v, v, 255]);
            }
        }
        out.push((name("mark.png"), png(W, H, &mark)));
    }
    for j in 0..300u64 {
        let d = texture(seed ^ (j + 1000).wrapping_mul(0xD6E8_FEB8_6659_FD93), W, H);
        out.push((format!("d{j:03}.png"), png(W, H, &d)));
    }
    out
}

/// 低频余弦叠加成的彩色纹理（`similar_set` 的底图与干扰图都是它）（每个通道各自一组随机系数），RGBA 不透明。
pub fn texture(seed: u64, w: u32, h: u32) -> Vec<u8> {
    let mut s = seed;
    let mut rnd = move || {
        s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f32 / (1u64 << 53) as f32
    };
    // 每通道 8×8 个低频项：幅度 ∈ [-1, 1]，相位固定为 0（纯余弦基），高频略衰减
    let mut coef = [[[0f32; 8]; 8]; 3];
    for ch in &mut coef {
        for (v, row) in ch.iter_mut().enumerate() {
            for (u, c) in row.iter_mut().enumerate() {
                *c = (rnd() * 2.0 - 1.0) / (1.0 + 0.15 * (u + v) as f32);
            }
        }
        ch[0][0] = 0.0;
    }
    // 可分离计算：先沿 x 把每行系数合成，再沿 y 合成，每像素只剩 8 次乘加
    let pi = std::f32::consts::PI;
    let cos_x: Vec<Vec<f32>> = (0..8)
        .map(|i| {
            (0..w)
                .map(|x| (pi * i as f32 * (x as f32 + 0.5) / w as f32).cos())
                .collect()
        })
        .collect();
    let cos_y: Vec<Vec<f32>> = (0..8)
        .map(|j| {
            (0..h)
                .map(|y| (pi * j as f32 * (y as f32 + 0.5) / h as f32).cos())
                .collect()
        })
        .collect();
    // rows[ch][j][x]
    let rows: Vec<Vec<Vec<f32>>> = coef
        .iter()
        .map(|ch| {
            (0..8)
                .map(|j| {
                    (0..w as usize)
                        .map(|x| (0..8).map(|i| ch[j][i] * cos_x[i][x]).sum())
                        .collect()
                })
                .collect()
        })
        .collect();
    let mut d = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h as usize {
        let cy: Vec<f32> = cos_y.iter().map(|r| r[y]).collect();
        for x in 0..w as usize {
            for ch in &rows {
                let v: f32 = ch.iter().zip(&cy).map(|(r, c)| r[x] * c).sum();
                d.push((128.0 + v * 28.0).clamp(0.0, 255.0) as u8);
            }
            d.push(255);
        }
    }
    d
}

#[cfg(test)]
mod gps_tests {
    use super::*;

    #[test]
    fn gps_exif_is_readable_by_kamadak() {
        let tiff = gps_exif(&GPS_SAMPLES[0].1);
        let exif = exif::Reader::new().read_raw(tiff).unwrap();
        assert!(
            exif.get_field(exif::Tag::GPSLatitude, exif::In::PRIMARY)
                .is_some()
        );
        assert!(
            exif.get_field(exif::Tag::GPSLongitudeRef, exif::In::PRIMARY)
                .is_some()
        );
    }

    #[test]
    fn jpeg_with_exif_is_readable() {
        let jpg = jpeg_with_exif(&gps_exif(&GPS_SAMPLES[2].1));
        let exif = exif::Reader::new()
            .read_from_container(&mut std::io::Cursor::new(&jpg))
            .unwrap();
        assert!(
            exif.get_field(exif::Tag::GPSAltitude, exif::In::PRIMARY)
                .is_some()
        );
        assert!(
            exif.get_field(exif::Tag::GPSAltitudeRef, exif::In::PRIMARY)
                .is_some()
        );
    }
}
