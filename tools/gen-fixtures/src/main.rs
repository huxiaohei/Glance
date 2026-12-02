use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use anyhow::Result;
use clap::{Parser, ValueEnum};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder};
use rand::Rng;

const NOISE_SIDE: u32 = 4096;
const HUGE_SIDE: u32 = 8000;
const HUGE_LINE_STEP: u32 = 500;
const MANY_SIDE: u32 = 256;
const MANY_DIRS: [&str; 3] = ["蜀国", "魏国", "吴国 备选"];
const ORIENTED_W: u32 = 600;
const ORIENTED_H: u32 = 300;
const ORIENTATIONS: [u16; 4] = [1, 3, 6, 8];

#[derive(Clone, Copy, ValueEnum)]
pub enum Preset {
    Transport,
    Huge,
    Many,
    /// 同一张横图分别带 EXIF 方向 1、3、6、8 的四个 JPEG。
    Oriented,
    /// V1.1-B 的新格式样张：svg/、tga/、tiff/、psd/、broken/（截断版本）与 mixed/（混合目录，16 张）。
    Formats,
    /// V1.1-C 的拍摄时间样张；`--count N`（N 大于 0）时改为直接造 N 张带递增拍摄时间的小 JPG。
    Shots,
    /// V1.1-D 的拍摄位置样张：六个带不同 GPS 的 JPEG（北东、南西、有海拔、海平面以下、0,0、残缺）。
    Gps,
    /// V1.2-C 的颜色校准样张：按占比拼的色块图（玫红 40%、灰底 3% 红点、深蓝 / 藏青 / 深灰、半透明等）。
    Colors,
    /// V1.2-C 的相似图样张：20 张底图各带 5 个变体（JPG、缩小、裁边、提亮、水印）加 300 张干扰图。
    Similar,
    /// V1.2-C 建索引计时样张：`--count`（默认 1000）张 4000×3000 的 JPEG，偶数号带 EXIF 缩略图、奇数号不带。
    Photos,
}

#[derive(Parser)]
#[command(about = "生成 Glance 实验用的测试样张")]
struct Cli {
    preset: Preset,
    #[arg(long)]
    out: PathBuf,
    /// 数量；`many` 默认 300，`photos` 默认 1000，`shots` 不给则造固定样张集合。
    #[arg(long)]
    count: Option<usize>,
}

pub fn generate(preset: Preset, out: &Path, count: usize) -> Result<Vec<PathBuf>> {
    fs::create_dir_all(out)?;
    match preset {
        Preset::Transport => transport(out),
        Preset::Huge => huge(out),
        Preset::Many => many(out, count),
        Preset::Oriented => oriented(out),
        Preset::Formats => formats(out),
        Preset::Shots => shots(out, count),
        Preset::Gps => gps(out),
        Preset::Colors => colors(out),
        Preset::Similar => similar(out),
        Preset::Photos => photos(out, count, PHOTO_W, PHOTO_H),
    }
}

fn write_png(path: &Path, rgb: &[u8], side: u32, compression: CompressionType) -> Result<()> {
    let writer = BufWriter::new(File::create(path)?);
    PngEncoder::new_with_quality(writer, compression, FilterType::NoFilter).write_image(
        rgb,
        side,
        side,
        ExtendedColorType::Rgb8,
    )?;
    Ok(())
}

fn transport(out: &Path) -> Result<Vec<PathBuf>> {
    let mut rgb = vec![0u8; (NOISE_SIDE * NOISE_SIDE * 3) as usize];
    rand::rng().fill_bytes(&mut rgb);
    let path = out.join("transport-50mb.png");
    write_png(&path, &rgb, NOISE_SIDE, CompressionType::Fast)?;
    Ok(vec![path])
}

fn huge(out: &Path) -> Result<Vec<PathBuf>> {
    let side = HUGE_SIDE as usize;
    let mut rgb = vec![0u8; side * side * 3];
    for (i, px) in rgb.chunks_exact_mut(3).enumerate() {
        let (x, y) = ((i % side) as u32, (i / side) as u32);
        if x % HUGE_LINE_STEP == 0 || y % HUGE_LINE_STEP == 0 {
            continue;
        }
        let v = (x * 255 / (HUGE_SIDE - 1)) as u8;
        px.copy_from_slice(&[v, v, v]);
    }
    let png = out.join("huge-8000.png");
    write_png(&png, &rgb, HUGE_SIDE, CompressionType::Default)?;
    let jpg = out.join("huge-8000.jpg");
    JpegEncoder::new_with_quality(BufWriter::new(File::create(&jpg)?), 90).write_image(
        &rgb,
        HUGE_SIDE,
        HUGE_SIDE,
        ExtendedColorType::Rgb8,
    )?;
    Ok(vec![png, jpg])
}

fn many(out: &Path, count: usize) -> Result<Vec<PathBuf>> {
    for dir in MANY_DIRS {
        fs::create_dir_all(out.join(dir))?;
    }
    let mut files = Vec::with_capacity(count);
    for n in 1..=count {
        let color = [
            (n * 37 % 256) as u8,
            (n * 91 % 256) as u8,
            (n * 53 % 256) as u8,
        ];
        let rgb = color.repeat((MANY_SIDE * MANY_SIDE) as usize);
        let path = out
            .join(MANY_DIRS[n % MANY_DIRS.len()])
            .join(format!("图 {n}.png"));
        write_png(&path, &rgb, MANY_SIDE, CompressionType::Default)?;
        files.push(path);
    }
    Ok(files)
}

/// 只含方向一项的大端 TIFF（EXIF 的主体，JPEG 编码器会补上 "Exif\0\0" 前缀）。
fn orientation_exif(orientation: u16) -> Vec<u8> {
    let mut tiff = b"MM\0\x2a\0\0\0\x08".to_vec();
    tiff.extend(1u16.to_be_bytes());
    tiff.extend(0x0112u16.to_be_bytes());
    tiff.extend(3u16.to_be_bytes());
    tiff.extend(1u32.to_be_bytes());
    tiff.extend(orientation.to_be_bytes());
    tiff.extend([0, 0]);
    tiff.extend(0u32.to_be_bytes());
    tiff
}

/// 一眼能看出朝向的横图：浅灰底，顶部一条红带，左上角一个深色方块。
fn oriented(out: &Path) -> Result<Vec<PathBuf>> {
    let (w, h) = (ORIENTED_W, ORIENTED_H);
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            let px = if x < h / 3 && y < h / 3 {
                [30, 30, 30]
            } else if y < h / 6 {
                [220, 40, 40]
            } else {
                [200, 200, 200]
            };
            rgb.extend(px);
        }
    }
    let mut files = Vec::with_capacity(ORIENTATIONS.len());
    for o in ORIENTATIONS {
        let path = out.join(format!("方向 {o}.jpg"));
        let mut encoder = JpegEncoder::new_with_quality(BufWriter::new(File::create(&path)?), 90);
        encoder.set_exif_metadata(orientation_exif(o))?;
        encoder.write_image(&rgb, w, h, ExtendedColorType::Rgb8)?;
        files.push(path);
    }
    Ok(files)
}

const FMT_W: u32 = 64;
const FMT_H: u32 = 48;

/// 渐变底加左上角深色方块，w×h 的 RGBA（带半透明右下角，供带透明的样张用）。
fn gradient_rgba(w: u32, h: u32) -> Vec<u8> {
    let mut v = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (r, g, b) = ((x * 255 / w) as u8, (y * 255 / h) as u8, 128u8);
            let a = if x > w * 3 / 4 && y > h * 3 / 4 {
                128
            } else {
                255
            };
            if x < w / 4 && y < h / 4 {
                v.extend([30, 30, 30, 255]);
            } else {
                v.extend([r, g, b, a]);
            }
        }
    }
    v
}

fn rgb_of(rgba: &[u8]) -> Vec<u8> {
    rgba.chunks_exact(4)
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect()
}

fn gray_of(rgba: &[u8]) -> Vec<u8> {
    rgba.chunks_exact(4).map(|p| p[1]).collect()
}

/// 把一行行像素上下翻转（TGA 的“自下而上”存储）。
fn flip_rows(px: &[u8], row_bytes: usize) -> Vec<u8> {
    px.chunks(row_bytes).rev().flatten().copied().collect()
}

fn write_file(dir: &Path, name: &str, bytes: &[u8], files: &mut Vec<PathBuf>) -> Result<()> {
    fs::create_dir_all(dir)?;
    let path = dir.join(name);
    fs::write(&path, bytes)?;
    files.push(path);
    Ok(())
}

fn tga_samples() -> Vec<(String, Vec<u8>)> {
    use glance_imaging::testkit::tga;
    let (w, h) = (FMT_W as u16, FMT_H as u16);
    let rgba = gradient_rgba(FMT_W, FMT_H);
    let mut out = Vec::new();
    // (名字, 类型, 位深, 每像素字节, alpha 位, 像素)
    let bgr: Vec<u8> = rgba
        .chunks_exact(4)
        .flat_map(|p| [p[2], p[1], p[0]])
        .collect();
    let bgra: Vec<u8> = rgba
        .chunks_exact(4)
        .flat_map(|p| [p[2], p[1], p[0], p[3]])
        .collect();
    let px16 = |alpha: bool| -> Vec<u8> {
        rgba.chunks_exact(4)
            .flat_map(|p| {
                let v: u16 = (u16::from(p[0] >> 3) << 10)
                    | (u16::from(p[1] >> 3) << 5)
                    | u16::from(p[2] >> 3)
                    | if alpha && p[3] >= 128 { 0x8000 } else { 0 };
                v.to_le_bytes()
            })
            .collect()
    };
    let idx: Vec<u8> = (0..FMT_W * FMT_H).map(|i| (i % 256) as u8).collect();
    let cases: Vec<(&str, u8, u8, u8, Vec<u8>)> = vec![
        ("gray8", 3, 8, 0, gray_of(&rgba)),
        ("palette8", 1, 8, 0, idx),
        ("rgb16", 2, 16, 0, px16(false)),
        ("rgba16", 2, 16, 1, px16(true)),
        ("rgb24", 2, 24, 0, bgr),
        ("rgba32", 2, 32, 8, bgra),
    ];
    for (name, ty, depth, alpha, pixels) in cases {
        let bpp = usize::from(depth).div_ceil(8);
        for (rle, rle_name) in [(false, "raw"), (true, "rle")] {
            let t = match (ty, rle) {
                (1, true) => 9,
                (2, true) => 10,
                (3, true) => 11,
                (t, false) => t,
                (t, true) => t,
            };
            for top_down in [false, true] {
                // 像素按“文件存储顺序”给：自下而上存储要翻转行序
                let stored = if top_down {
                    pixels.clone()
                } else {
                    flip_rows(&pixels, usize::from(w) * bpp)
                };
                let dir = if top_down { "topdown" } else { "bottomup" };
                out.push((
                    format!("{name}-{rle_name}-{dir}.tga"),
                    tga(w, h, t, depth, alpha, top_down, &stored),
                ));
            }
        }
    }
    out
}

fn tiff_with(compression: tiff::encoder::Compression, kind: &str, rgba: &[u8]) -> Vec<u8> {
    use std::io::Cursor;
    use tiff::encoder::{TiffEncoder, colortype};
    let mut out = Cursor::new(Vec::new());
    let mut enc = TiffEncoder::new(&mut out)
        .unwrap()
        .with_compression(compression);
    match kind {
        "rgb8" => enc
            .write_image::<colortype::RGB8>(FMT_W, FMT_H, &rgb_of(rgba))
            .unwrap(),
        "rgba8" => enc
            .write_image::<colortype::RGBA8>(FMT_W, FMT_H, rgba)
            .unwrap(),
        _ => enc
            .write_image::<colortype::Gray8>(FMT_W, FMT_H, &gray_of(rgba))
            .unwrap(),
    }
    out.into_inner()
}

fn tiff_samples() -> Vec<(String, Vec<u8>)> {
    use glance_imaging::testkit;
    use tiff::encoder::{Compression, DeflateLevel};
    let rgba = gradient_rgba(FMT_W, FMT_H);
    let mut out = Vec::new();
    let comps: [(&str, Compression); 3] = [
        ("none", Compression::Uncompressed),
        ("lzw", Compression::Lzw),
        ("deflate", Compression::Deflate(DeflateLevel::Balanced)),
    ];
    for kind in ["rgb8", "rgba8", "gray8"] {
        for (cname, c) in comps {
            out.push((format!("{kind}-{cname}.tif"), tiff_with(c, kind, &rgba)));
        }
    }
    out.push(("rgb16.tif".into(), testkit::tiff_rgb16(FMT_W, FMT_H, None)));
    for o in [3u16, 6, 8] {
        out.push((
            format!("rgb16-方向{o}.tif"),
            testkit::tiff_rgb16(FMT_W, FMT_H, Some(o)),
        ));
    }
    out.push(("cmyk8.tif".into(), testkit::tiff_cmyk8(FMT_W, FMT_H)));
    out.push(("多页.tiff".into(), testkit::tiff_multipage(FMT_W, FMT_H, 3)));
    out
}

fn svg_samples() -> Vec<(String, Vec<u8>)> {
    let svg = |s: &str| s.as_bytes().to_vec();
    vec![
        (
            "基础.svg".into(),
            svg(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="120" viewBox="0 0 200 120"><rect width="200" height="120" fill="#fdf6e3"/><circle cx="60" cy="60" r="40" fill="#d33"/><path d="M110 20 L180 100 L110 100 Z" fill="#268bd2"/></svg>"##,
            ),
        ),
        (
            "无声明尺寸.svg".into(),
            svg(
                r##"<svg xmlns="http://www.w3.org/2000/svg"><rect x="0" y="0" width="300" height="150" fill="#859900"/><circle cx="150" cy="75" r="50" fill="#fff"/></svg>"##,
            ),
        ),
        (
            "带脚本.svg".into(),
            svg(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="80"><script>alert(1)</script><rect width="120" height="80" fill="#6c71c4" onload="alert(2)"/></svg>"##,
            ),
        ),
        (
            "带外链图片.svg".into(),
            svg(
                r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="160" height="100"><rect width="160" height="100" fill="#eee8d5"/><image href="http://127.0.0.1:9/never.png" width="80" height="100"/><image xlink:href="https://example.invalid/a.png" x="80" width="80" height="100"/></svg>"##,
            ),
        ),
        (
            "带本机文件引用.svg".into(),
            svg(
                r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="160" height="100"><rect width="160" height="100" fill="#eee8d5"/><image xlink:href="file:///etc/hosts" width="80" height="100"/><image href="../secret.png" x="80" width="80" height="100"/></svg>"##,
            ),
        ),
        (
            "带动画.svg".into(),
            svg(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="120"><circle cx="20" cy="60" r="15" fill="#cb4b16"><animate attributeName="cx" from="20" to="100" dur="2s" repeatCount="indefinite"/></circle></svg>"##,
            ),
        ),
        (
            "带文字.svg".into(),
            svg(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="240" height="80"><rect width="240" height="80" fill="#fff"/><text x="12" y="52" font-size="36" font-family="sans-serif" fill="#073642">Glance 看图</text></svg>"##,
            ),
        ),
    ]
}

fn psd_samples() -> Vec<(String, Vec<u8>)> {
    use glance_imaging::psd::PsdMode;
    use glance_imaging::testkit::{PsdSpec, psd};
    let (w, h) = (FMT_W, FMT_H);
    let n = (w * h) as usize;
    let rgba = gradient_rgba(w, h);
    // 平面排布：每个通道连续 n 个样本
    let plane = |c: usize| -> Vec<u8> { rgba.chunks_exact(4).map(|p| p[c]).collect() };
    let be16 = |p: Vec<u8>| -> Vec<u8> { p.iter().flat_map(|&v| [v, v]).collect() };
    let rgb8: Vec<u8> = (0..3).flat_map(plane).collect();
    let rgba8: Vec<u8> = (0..4).flat_map(plane).collect();
    let rgb16: Vec<u8> = (0..3).flat_map(|c| be16(plane(c))).collect();
    let gray8 = plane(1);
    let cmyk8: Vec<u8> = (0..4)
        .flat_map(|c| vec![if c == 3 { 0 } else { 40 * c as u8 }; n])
        .collect();
    let spec = |mode, depth, channels, rle, merged, transparent, pixels: Vec<u8>| PsdSpec {
        w,
        h,
        mode,
        depth,
        channels,
        rle,
        merged,
        transparent,
        icc: None,
        layer_bytes: 0,
        pixels,
    };
    vec![
        (
            "rgb8-raw.psd".into(),
            psd(spec(PsdMode::Rgb, 8, 3, false, true, false, rgb8.clone())),
        ),
        (
            "rgb8-rle.psd".into(),
            psd(spec(PsdMode::Rgb, 8, 3, true, true, false, rgb8.clone())),
        ),
        (
            "rgba8-带透明.psd".into(),
            psd(spec(PsdMode::Rgb, 8, 4, true, true, true, rgba8)),
        ),
        (
            "rgb16-raw.psd".into(),
            psd(spec(PsdMode::Rgb, 16, 3, false, true, false, rgb16)),
        ),
        (
            "gray8-raw.psd".into(),
            psd(spec(PsdMode::Gray, 8, 1, false, true, false, gray8)),
        ),
        (
            "cmyk8-raw.psd".into(),
            psd(spec(PsdMode::Cmyk, 8, 4, false, true, false, cmyk8)),
        ),
        // 没有合成图：版本信息资源声明 hasRealMergedData = 0
        (
            "无合成图.psd".into(),
            psd(spec(PsdMode::Rgb, 8, 3, false, false, false, rgb8)),
        ),
    ]
}

/// 每种格式一份“好”样张的字节，供截断与混合目录取用。
fn png_bytes() -> Result<Vec<u8>> {
    let rgb = rgb_of(&gradient_rgba(FMT_W, FMT_H));
    let mut buf = Vec::new();
    PngEncoder::new(&mut buf).write_image(&rgb, FMT_W, FMT_H, ExtendedColorType::Rgb8)?;
    Ok(buf)
}

fn jpg_bytes() -> Result<Vec<u8>> {
    let rgb = rgb_of(&gradient_rgba(FMT_W, FMT_H));
    let mut buf = Vec::new();
    JpegEncoder::new_with_quality(&mut buf, 90).write_image(
        &rgb,
        FMT_W,
        FMT_H,
        ExtendedColorType::Rgb8,
    )?;
    Ok(buf)
}

fn formats(out: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let groups = [
        ("svg", svg_samples()),
        ("tga", tga_samples()),
        ("tiff", tiff_samples()),
        ("psd", psd_samples()),
    ];
    for (dir, samples) in &groups {
        for (name, bytes) in samples {
            write_file(&out.join(dir), name, bytes, &mut files)?;
        }
    }
    // 截断版本：每种格式各取一份常规样张，砍掉后半段。
    let pick = |dir: &str, name: &str| -> Vec<u8> {
        let (_, samples) = groups.iter().find(|(d, _)| *d == dir).unwrap();
        samples.iter().find(|(n, _)| n == name).unwrap().1.clone()
    };
    let broken = [
        ("基础-截断.svg", pick("svg", "基础.svg")),
        ("rgb24-截断.tga", pick("tga", "rgb24-raw-topdown.tga")),
        ("rgb8-截断.tif", pick("tiff", "rgb8-none.tif")),
        ("rgb8-截断.psd", pick("psd", "rgb8-raw.psd")),
    ];
    for (name, bytes) in broken {
        write_file(
            &out.join("broken"),
            name,
            &bytes[..bytes.len() / 2],
            &mut files,
        )?;
    }
    // 混合目录：8 种扩展名各两张，共 16 张，用来数张数、看排序与分组。
    let png = png_bytes()?;
    let jpg = jpg_bytes()?;
    let mixed = [
        ("svg", pick("svg", "基础.svg")),
        ("tga", pick("tga", "rgb24-raw-topdown.tga")),
        ("tif", pick("tiff", "rgb8-none.tif")),
        ("tiff", pick("tiff", "rgb8-lzw.tif")),
        ("psd", pick("psd", "rgb8-raw.psd")),
        ("png", png),
        ("jpg", jpg.clone()),
        ("jpeg", jpg),
    ];
    for (ext, bytes) in mixed {
        for n in 1..=2 {
            write_file(
                &out.join("mixed"),
                &format!("样张 {ext} {n}.{ext}"),
                &bytes,
                &mut files,
            )?;
        }
    }
    Ok(files)
}

const SHOT_W: u32 = 32;
const SHOT_H: u32 = 24;
/// 所有样张统一的修改时间：2026-11-20 12:00:00（按 UTC 折算，不引入时区库）。
const SHOT_MTIME_SECS: u64 = 1_795_176_000;

/// 带拍摄时间的大端 TIFF：IFD0 里放 `DateTime`（可选）与指向 Exif IFD 的指针（有原始时间或亚秒时），
/// Exif IFD 里放 `DateTimeOriginal`、`SubSecTimeOriginal`。
fn shot_exif(original: Option<&str>, modified: Option<&str>, subsec: Option<&str>) -> Vec<u8> {
    fn ascii(s: &str) -> Vec<u8> {
        let mut v = s.as_bytes().to_vec();
        v.push(0);
        v
    }
    let has_exif_ifd = original.is_some() || subsec.is_some();
    let n0 = usize::from(modified.is_some()) + usize::from(has_exif_ifd);
    let ifd0_len = 2 + n0 * 12 + 4;
    let ifd0_at = 8usize;
    // 数据区排布：IFD0 之后依次是 DateTime 的值、Exif IFD、Exif IFD 的值
    let dt_value = modified.map(ascii);
    let dt_at = ifd0_at + ifd0_len;
    let exif_ifd_at = dt_at + dt_value.as_ref().map_or(0, Vec::len);
    let orig_value = original.map(ascii);
    let sub_value = subsec.map(ascii);
    let n1 = usize::from(orig_value.is_some()) + usize::from(sub_value.is_some());
    let exif_ifd_len = 2 + n1 * 12 + 4;
    let value_at = exif_ifd_at + exif_ifd_len;

    let entry = |out: &mut Vec<u8>, tag: u16, ty: u16, count: u32, value: u32| {
        out.extend(tag.to_be_bytes());
        out.extend(ty.to_be_bytes());
        out.extend(count.to_be_bytes());
        out.extend(value.to_be_bytes());
    };
    let mut tiff = b"MM\0\x2a\0\0\0\x08".to_vec();
    tiff.extend((n0 as u16).to_be_bytes());
    if let Some(v) = &dt_value {
        entry(&mut tiff, 0x0132, 2, v.len() as u32, dt_at as u32);
    }
    if has_exif_ifd {
        entry(&mut tiff, 0x8769, 4, 1, exif_ifd_at as u32);
    }
    tiff.extend(0u32.to_be_bytes());
    if let Some(v) = &dt_value {
        tiff.extend(v);
    }
    tiff.extend((n1 as u16).to_be_bytes());
    let mut tail: Vec<u8> = Vec::new();
    if let Some(v) = &orig_value {
        entry(&mut tiff, 0x9003, 2, v.len() as u32, value_at as u32);
        tail.extend(v);
    }
    if let Some(v) = &sub_value {
        // 不足四字节的值直接放在条目里（左对齐）
        let mut inline = v.clone();
        inline.resize(4, 0);
        tiff.extend(0x9291u16.to_be_bytes());
        tiff.extend(2u16.to_be_bytes());
        tiff.extend((v.len() as u32).to_be_bytes());
        tiff.extend(&inline);
    }
    tiff.extend(0u32.to_be_bytes());
    tiff.extend(tail);
    tiff
}

/// 一张小 JPG，色块随 `seed` 变；`exif` 为 None 时不带 EXIF。
fn shot_jpg(path: &Path, seed: u32, exif: Option<Vec<u8>>) -> Result<()> {
    let color = [
        (seed * 37 % 256) as u8,
        (seed * 91 % 256) as u8,
        (seed * 53 % 256) as u8,
    ];
    let rgb = color.repeat((SHOT_W * SHOT_H) as usize);
    let mut encoder = JpegEncoder::new_with_quality(BufWriter::new(File::create(path)?), 90);
    if let Some(exif) = exif {
        encoder.set_exif_metadata(exif)?;
    }
    encoder.write_image(&rgb, SHOT_W, SHOT_H, ExtendedColorType::Rgb8)?;
    Ok(())
}

fn set_shot_mtime(files: &[PathBuf]) -> Result<()> {
    let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(SHOT_MTIME_SECS);
    for f in files {
        File::options().write(true).open(f)?.set_modified(t)?;
    }
    Ok(())
}

/// 自 1970-01-01 起的天数换成公历年月日（Howard Hinnant 的算法）。
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// 2026-11-01 00:00:00 之后第 `secs` 秒的 EXIF 时间串。
fn exif_time_from(secs: u64) -> String {
    const BASE_DAYS: i64 = 20_758; // 2026-11-01 自 1970-01-01 起的天数
    let days = BASE_DAYS + (secs / 86_400) as i64;
    let (y, m, d) = civil_from_days(days);
    let r = secs % 86_400;
    format!(
        "{y:04}:{m:02}:{d:02} {:02}:{:02}:{:02}",
        r / 3600,
        r % 3600 / 60,
        r % 60
    )
}

/// 文件名与时间顺序无关：按序号散列。
fn scrambled(n: usize) -> String {
    format!("IMG_{:04}", (n * 7919 + 1301) % 10_000)
}

fn shots(out: &Path, count: usize) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    if count > 0 {
        for n in 0..count {
            let path = out.join(format!("{}-{n}.jpg", scrambled(n)));
            let exif = shot_exif(Some(&exif_time_from(n as u64 * 30)), None, None);
            shot_jpg(&path, n as u32, Some(exif))?;
            files.push(path);
        }
        set_shot_mtime(&files)?;
        return Ok(files);
    }
    for d in ["相机", "手机"] {
        fs::create_dir_all(out.join(d))?;
    }
    // 带 DateTimeOriginal 的 JPG：跨 4 天，两个子目录的日期交叉
    let dated: [(&str, &str); 9] = [
        ("相机", "2026:11:01 10:00:00"),
        ("相机", "2026:11:02 09:30:00"),
        ("相机", "2026:11:03 14:15:00"),
        ("相机", "2026:11:04 08:00:00"),
        ("手机", "2026:11:01 18:20:00"),
        ("手机", "2026:11:02 12:00:00"),
        ("手机", "2026:11:03 07:45:00"),
        ("手机", "2026:11:04 21:10:00"),
        ("手机", "2026:11:02 20:00:00"),
    ];
    let mut seed = 0u32;
    let mut next_seed = || {
        seed += 1;
        seed
    };
    for (n, (dir, time)) in dated.iter().enumerate() {
        let path = out.join(dir).join(format!("{}.jpg", scrambled(n)));
        shot_jpg(&path, next_seed(), Some(shot_exif(Some(time), None, None)))?;
        files.push(path);
    }
    // 跨午夜连拍 4 张（名字顺序与时间顺序不一致）
    for (name, time) in [
        ("午夜-丙", "2026:11:03 00:00:00"),
        ("午夜-甲", "2026:11:02 23:59:58"),
        ("午夜-丁", "2026:11:03 00:00:01"),
        ("午夜-乙", "2026:11:02 23:59:59"),
    ] {
        let path = out.join("相机").join(format!("{name}.jpg"));
        shot_jpg(&path, next_seed(), Some(shot_exif(Some(time), None, None)))?;
        files.push(path);
    }
    // 同一秒两张，亚秒 "10" 与 "90"
    for (name, sub) in [("同秒-后", "90"), ("同秒-先", "10")] {
        let path = out.join("手机").join(format!("{name}.jpg"));
        let exif = shot_exif(Some("2026:11:03 12:00:00"), None, Some(sub));
        shot_jpg(&path, next_seed(), Some(exif))?;
        files.push(path);
    }
    // 只有 DateTime
    let path = out.join("只有修改时间.jpg");
    shot_jpg(
        &path,
        next_seed(),
        Some(shot_exif(None, Some("2026:11:02 08:08:08"), None)),
    )?;
    files.push(path);
    // 全零日期
    let path = out.join("全零日期.jpg");
    shot_jpg(
        &path,
        next_seed(),
        Some(shot_exif(Some("0000:00:00 00:00:00"), None, None)),
    )?;
    files.push(path);
    // EXIF 被截断：APP1 段合法，TIFF 内部在 Exif IFD 条目表中间断掉
    let full = shot_exif(Some("2026:11:02 08:08:08"), None, None);
    let exif_ifd_at = u32::from_be_bytes(full[18..22].try_into().unwrap()) as usize;
    let path = out.join("EXIF截断.jpg");
    shot_jpg(&path, next_seed(), Some(full[..exif_ifd_at + 4].to_vec()))?;
    files.push(path);
    // 不带 EXIF 的 PNG 三张
    for (dir, name) in [
        ("", "无EXIF-1.png"),
        ("相机", "无EXIF-2.png"),
        ("手机", "无EXIF-3.png"),
    ] {
        let rgb = [(next_seed() * 40 % 256) as u8, 90, 160].repeat((SHOT_W * SHOT_H) as usize);
        let path = out.join(dir).join(name);
        write_png_dims(&path, &rgb, SHOT_W, SHOT_H)?;
        files.push(path);
    }
    set_shot_mtime(&files)?;
    Ok(files)
}

fn gps(out: &Path) -> Result<Vec<PathBuf>> {
    use glance_imaging::testkit::{GPS_SAMPLES, gps_exif, jpeg_with_exif};
    let mut files = Vec::new();
    for (name, spec) in GPS_SAMPLES.iter() {
        let path = out.join(format!("{name}.jpg"));
        fs::write(&path, jpeg_with_exif(&gps_exif(spec)))?;
        files.push(path);
    }
    Ok(files)
}

fn colors(out: &Path) -> Result<Vec<PathBuf>> {
    use glance_imaging::testkit::color_blocks;
    const ROSE: [u8; 4] = [0xE0, 0x45, 0x7B, 255];
    const GRAY: [u8; 4] = [128, 128, 128, 255];
    const RED: [u8; 4] = [220, 40, 30, 255];
    const PURE_RED: [u8; 4] = [255, 0, 0, 255];
    const NAVY: [u8; 4] = [25, 45, 110, 255];
    const DEEP_BLUE: [u8; 4] = [30, 60, 160, 255];
    const DARK_GRAY: [u8; 4] = [60, 60, 60, 255];
    const WHITE: [u8; 4] = [255, 255, 255, 255];
    const BLACK: [u8; 4] = [0, 0, 0, 255];
    const CLEAR: [u8; 4] = [0, 0, 0, 0];
    type Blocks<'a> = &'a [([u8; 4], f32)];
    let samples: [(&str, Blocks); 12] = [
        ("rose40_gray60", &[(ROSE, 0.4), (GRAY, 0.6)]),
        ("gray97_red3", &[(GRAY, 0.97), (RED, 0.03)]),
        ("navy", &[(NAVY, 1.0)]),
        ("deepblue", &[(DEEP_BLUE, 1.0)]),
        ("darkgray", &[(DARK_GRAY, 1.0)]),
        ("gray", &[(GRAY, 1.0)]),
        ("purered35_gray65", &[(PURE_RED, 0.35), (GRAY, 0.65)]),
        ("white", &[(WHITE, 1.0)]),
        ("black", &[(BLACK, 1.0)]),
        ("clear20_gray80", &[(CLEAR, 0.2), (GRAY, 0.8)]),
        ("red50_navy50", &[(RED, 0.5), (NAVY, 0.5)]),
        ("white70_black30", &[(WHITE, 0.7), (BLACK, 0.3)]),
    ];
    let mut files = Vec::new();
    for (name, blocks) in samples {
        let path = out.join(format!("{name}.png"));
        fs::write(&path, color_blocks(200, 100, blocks))?;
        files.push(path);
    }
    Ok(files)
}

fn similar(out: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for (name, bytes) in glance_imaging::testkit::similar_set(7) {
        let path = out.join(name);
        fs::write(&path, bytes)?;
        files.push(path);
    }
    Ok(files)
}

const PHOTO_W: u32 = 4000;
const PHOTO_H: u32 = 3000;
const PHOTO_THUMB_W: u32 = 160;
const PHOTO_THUMB_H: u32 = 120;

/// 照片样张：低频彩色纹理叠逐像素噪声（让 JPEG 的体积与解码量接近真实照片），质量 90。
/// 每张都带 EXIF（相机名与拍摄时间）；偶数号另在 IFD1 里带一张 160×120 的 JPEG 缩略图。
/// 多线程生成，文件名 `IMG_NNNN.jpg`。
fn photos(out: &Path, count: usize, w: u32, h: u32) -> Result<Vec<PathBuf>> {
    let files: Vec<PathBuf> = (0..count)
        .map(|n| out.join(format!("IMG_{n:04}.jpg")))
        .collect();
    let threads = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(count.max(1));
    std::thread::scope(|s| -> Result<()> {
        let handles: Vec<_> = (0..threads)
            .map(|t| {
                let files = &files;
                s.spawn(move || -> Result<()> {
                    for n in (t..count).step_by(threads) {
                        fs::write(&files[n], photo_jpg(n as u64, w, h, n % 2 == 0)?)?;
                    }
                    Ok(())
                })
            })
            .collect();
        for h in handles {
            h.join().expect("生成线程 panic")?;
        }
        Ok(())
    })?;
    Ok(files)
}

fn photo_jpg(n: u64, w: u32, h: u32, with_thumb: bool) -> Result<Vec<u8>> {
    let rgba =
        glance_imaging::testkit::texture(n.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5EED, w, h);
    let mut rng = n.wrapping_add(1).wrapping_mul(0xD6E8_FEB8_6659_FD93);
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for px in rgba.chunks_exact(4) {
        // xorshift64：每像素一个随机数，三通道各取 4 位作 ±8 的噪声
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        for (c, v) in px[..3].iter().enumerate() {
            let noise = ((rng >> (c * 4)) & 15) as i32 - 8;
            rgb.push((i32::from(*v) + noise).clamp(0, 255) as u8);
        }
    }
    let thumb = if with_thumb {
        Some(photo_thumb(&rgb, w, h)?)
    } else {
        None
    };
    let exif = photo_exif(n, thumb.as_deref());
    let mut bytes = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut bytes, 90);
    encoder.set_exif_metadata(exif)?;
    encoder.write_image(&rgb, w, h, ExtendedColorType::Rgb8)?;
    Ok(bytes)
}

/// 最近邻缩成 160×120 的 JPEG（质量 75）。
fn photo_thumb(rgb: &[u8], w: u32, h: u32) -> Result<Vec<u8>> {
    let (tw, th) = (PHOTO_THUMB_W, PHOTO_THUMB_H);
    let mut small = Vec::with_capacity((tw * th * 3) as usize);
    for y in 0..th {
        for x in 0..tw {
            let (sx, sy) = (x * w / tw, y * h / th);
            let at = ((sy * w + sx) * 3) as usize;
            small.extend_from_slice(&rgb[at..at + 3]);
        }
    }
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, 75).write_image(
        &small,
        tw,
        th,
        ExtendedColorType::Rgb8,
    )?;
    Ok(out)
}

/// 大端 TIFF：IFD0（Make、Model、Exif IFD 指针）→ Exif IFD（DateTimeOriginal）；
/// 有缩略图时 IFD0 的下一个 IFD 是 IFD1（Compression = 6、JPEGInterchangeFormat 与长度），缩略图字节放在最后。
fn photo_exif(n: u64, thumb: Option<&[u8]>) -> Vec<u8> {
    fn ascii(s: &str) -> Vec<u8> {
        let mut v = s.as_bytes().to_vec();
        v.push(0);
        if v.len() % 2 == 1 {
            v.push(0);
        }
        v
    }
    fn entry(out: &mut Vec<u8>, tag: u16, ty: u16, count: u32, value: [u8; 4]) {
        out.extend(tag.to_be_bytes());
        out.extend(ty.to_be_bytes());
        out.extend(count.to_be_bytes());
        out.extend(value);
    }
    let make = ascii("Glance");
    let model = ascii("Fixture Cam");
    let time = exif_time_from(n * 60);
    let time = ascii(&time);
    let ifd0_at = 8u32;
    let ifd0_len = 2 + 3 * 12 + 4;
    let make_at = ifd0_at + ifd0_len;
    let model_at = make_at + make.len() as u32;
    let exif_at = model_at + model.len() as u32;
    let exif_len = 2 + 12 + 4;
    let time_at = exif_at + exif_len;
    let ifd1_at = time_at + time.len() as u32;
    let ifd1_len = 2 + 3 * 12 + 4;
    let thumb_at = ifd1_at + ifd1_len;

    let mut t = b"MM\0\x2a\0\0\0\x08".to_vec();
    t.extend(3u16.to_be_bytes());
    entry(&mut t, 0x010F, 2, 7, make_at.to_be_bytes());
    entry(&mut t, 0x0110, 2, 12, model_at.to_be_bytes());
    entry(&mut t, 0x8769, 4, 1, exif_at.to_be_bytes());
    let next = if thumb.is_some() { ifd1_at } else { 0 };
    t.extend(next.to_be_bytes());
    t.extend(&make);
    t.extend(&model);
    t.extend(1u16.to_be_bytes());
    entry(&mut t, 0x9003, 2, 20, time_at.to_be_bytes());
    t.extend(0u32.to_be_bytes());
    t.extend(&time);
    if let Some(thumb) = thumb {
        t.extend(3u16.to_be_bytes());
        entry(&mut t, 0x0103, 3, 1, [0, 6, 0, 0]);
        entry(&mut t, 0x0201, 4, 1, thumb_at.to_be_bytes());
        entry(&mut t, 0x0202, 4, 1, (thumb.len() as u32).to_be_bytes());
        t.extend(0u32.to_be_bytes());
        t.extend(thumb);
    }
    t
}

fn write_png_dims(path: &Path, rgb: &[u8], w: u32, h: u32) -> Result<()> {
    PngEncoder::new(BufWriter::new(File::create(path)?)).write_image(
        rgb,
        w,
        h,
        ExtendedColorType::Rgb8,
    )?;
    Ok(())
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let count = cli.count.unwrap_or(match cli.preset {
        Preset::Shots => 0,
        Preset::Photos => 1000,
        _ => 300,
    });
    for file in generate(cli.preset, &cli.out, count)? {
        println!("{}", file.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transport_preset_is_about_50mb() {
        let dir = tempfile::tempdir().unwrap();
        let files = generate(Preset::Transport, dir.path(), 0).unwrap();
        let len = std::fs::metadata(&files[0]).unwrap().len();
        assert!((45_000_000..60_000_000).contains(&len), "实际 {len}");
        assert_eq!(image::image_dimensions(&files[0]).unwrap(), (4096, 4096));
    }

    #[test]
    fn huge_preset_is_8000_square() {
        let dir = tempfile::tempdir().unwrap();
        let files = generate(Preset::Huge, dir.path(), 0).unwrap();
        assert_eq!(files.len(), 2);
        for f in &files {
            assert_eq!(image::image_dimensions(f).unwrap(), (8000, 8000));
        }
    }

    #[test]
    fn oriented_preset_has_four_orientations_of_one_landscape_image() {
        let dir = tempfile::tempdir().unwrap();
        let files = generate(Preset::Oriented, dir.path(), 0).unwrap();
        let mut seen = vec![];
        for f in &files {
            let mut decoder = image::ImageReader::open(f).unwrap().into_decoder().unwrap();
            use image::ImageDecoder;
            assert_eq!(decoder.dimensions(), (ORIENTED_W, ORIENTED_H));
            seen.push(decoder.orientation().unwrap());
        }
        use image::metadata::Orientation::*;
        assert_eq!(seen, vec![NoTransforms, Rotate180, Rotate90, Rotate270]);
    }

    #[test]
    fn many_preset_spreads_over_three_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let files = generate(Preset::Many, dir.path(), 9).unwrap();
        assert_eq!(files.len(), 9);
        for sub in ["蜀国", "魏国", "吴国 备选"] {
            assert_eq!(std::fs::read_dir(dir.path().join(sub)).unwrap().count(), 3);
        }
    }

    #[test]
    fn colors_preset_writes_all() {
        let dir = tempfile::tempdir().unwrap();
        let files = generate(Preset::Colors, dir.path(), 0).unwrap();
        assert_eq!(files.len(), 12);
        for f in &files {
            assert_eq!(
                image::image_dimensions(f).unwrap(),
                (200, 100),
                "{}",
                f.display()
            );
        }
        let names: Vec<_> = files
            .iter()
            .map(|f| f.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert!(names.contains(&"rose40_gray60.png".to_string()));
    }

    #[test]
    fn similar_preset_writes_all() {
        let dir = tempfile::tempdir().unwrap();
        let files = generate(Preset::Similar, dir.path(), 0).unwrap();
        // 20 张底图 × 6（原图加 5 个变体）+ 300 张干扰图
        assert_eq!(files.len(), 20 * 6 + 300);
        let on_disk = std::fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(on_disk, files.len());
        for f in &files {
            let bytes = std::fs::read(f).unwrap();
            assert!(
                glance_imaging::src_format_of(&bytes).is_some(),
                "{}",
                f.display()
            );
        }
    }

    #[test]
    fn formats_preset_writes_all() {
        use glance_imaging::{SrcFormat, decode_rgba, src_format_of};
        let dir = tempfile::tempdir().unwrap();
        generate(Preset::Formats, dir.path(), 0).unwrap();
        let list = |sub: &str| -> Vec<PathBuf> {
            let mut v: Vec<_> = std::fs::read_dir(dir.path().join(sub))
                .unwrap()
                .map(|e| e.unwrap().path())
                .collect();
            v.sort();
            v
        };
        for (sub, expect) in [
            ("svg", SrcFormat::Svg),
            ("tga", SrcFormat::Tga),
            ("tiff", SrcFormat::Tiff),
            ("psd", SrcFormat::Psd),
        ] {
            let files = list(sub);
            assert!(!files.is_empty(), "{sub} 为空");
            for f in files {
                let bytes = std::fs::read(&f).unwrap();
                assert_eq!(src_format_of(&bytes), Some(expect), "{}", f.display());
            }
        }
        let broken = list("broken");
        assert_eq!(broken.len(), 4);
        for f in broken {
            let bytes = std::fs::read(&f).unwrap();
            assert!(
                decode_rgba(&bytes, 100_000_000).is_err(),
                "{} 竟能解码",
                f.display()
            );
        }
        assert_eq!(list("mixed").len(), 16);
    }

    fn all_files(dir: &Path) -> Vec<PathBuf> {
        let mut out = vec![];
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                out.extend(all_files(&p));
            } else {
                out.push(p);
            }
        }
        out.sort();
        out
    }

    fn contains(hay: &[u8], needle: &[u8]) -> bool {
        hay.windows(needle.len()).any(|w| w == needle)
    }

    #[test]
    fn shots_preset_writes_expected_times() {
        let dir = tempfile::tempdir().unwrap();
        generate(Preset::Shots, dir.path(), 0).unwrap();
        let files = all_files(dir.path());
        assert_eq!(files.len(), 21, "{files:?}");
        let mtimes: std::collections::HashSet<_> = files
            .iter()
            .map(|f| std::fs::metadata(f).unwrap().modified().unwrap())
            .collect();
        assert_eq!(mtimes.len(), 1, "修改时间应全相同");
        let jpgs = files
            .iter()
            .filter(|f| f.extension().unwrap() == "jpg")
            .count();
        let pngs = files.len() - jpgs;
        assert_eq!((jpgs, pngs), (18, 3));
        let blobs: Vec<Vec<u8>> = files.iter().map(|f| std::fs::read(f).unwrap()).collect();
        for needle in [
            "2026:11:02 23:59:58",
            "2026:11:02 23:59:59",
            "2026:11:03 00:00:00",
            "2026:11:03 00:00:01",
            "0000:00:00 00:00:00",
        ] {
            assert!(
                blobs.iter().any(|b| contains(b, needle.as_bytes())),
                "找不到 {needle}"
            );
        }
        for d in ["相机", "手机"] {
            assert!(dir.path().join(d).is_dir());
        }
        // 能读出尺寸（含 EXIF 被截断的那张）
        for f in &files {
            image::image_dimensions(f).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        }
    }

    #[test]
    fn shots_count_generates_n_files() {
        let dir = tempfile::tempdir().unwrap();
        let files = generate(Preset::Shots, dir.path(), 20).unwrap();
        assert_eq!(files.len(), 20);
        let on_disk = all_files(dir.path());
        assert_eq!(on_disk.len(), 20);
        assert!(on_disk.iter().all(|f| f.extension().unwrap() == "jpg"));
    }

    #[test]
    fn photos_preset_alternates_exif_thumbnails() {
        let dir = tempfile::tempdir().unwrap();
        let files = photos(dir.path(), 4, 64, 48).unwrap();
        assert_eq!(files.len(), 4);
        assert_eq!(all_files(dir.path()).len(), 4);
        for (n, f) in files.iter().enumerate() {
            assert_eq!(image::image_dimensions(f).unwrap(), (64, 48));
            let bytes = std::fs::read(f).unwrap();
            let exif = exif::Reader::new()
                .read_from_container(&mut std::io::Cursor::new(&bytes))
                .unwrap();
            let model = exif.get_field(exif::Tag::Model, exif::In::PRIMARY).unwrap();
            assert_eq!(model.display_value().to_string(), "\"Fixture Cam\"");
            assert!(
                exif.get_field(exif::Tag::DateTimeOriginal, exif::In::PRIMARY)
                    .is_some()
            );
            let thumb = exif.get_field(exif::Tag::JPEGInterchangeFormat, exif::In::THUMBNAIL);
            let len = exif.get_field(exif::Tag::JPEGInterchangeFormatLength, exif::In::THUMBNAIL);
            if n % 2 == 0 {
                let at = thumb.unwrap().value.get_uint(0).unwrap() as usize;
                let len = len.unwrap().value.get_uint(0).unwrap() as usize;
                let tiff = exif.buf();
                let jpg = &tiff[at..at + len];
                assert_eq!(&jpg[..3], &[0xFF, 0xD8, 0xFF], "第 {n} 张的缩略图不是 JPEG");
                assert_eq!(image::load_from_memory(jpg).unwrap().width(), 160);
            } else {
                assert!(thumb.is_none(), "第 {n} 张不该带缩略图");
            }
        }
    }
}
