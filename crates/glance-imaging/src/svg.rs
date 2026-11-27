//! SVG：文本判断、尺寸与用 resvg 栅格化。
//!
//! 安全边界：只放行 `data:` 地址的内嵌图片，任何文件路径与网址都解析为空，
//! `resources_dir` 为 None；resvg 本身不执行脚本、不发网络请求、不播放动画。

#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{self, fontdb};
use serde::{Deserialize, Serialize};

use crate::error::ImagingError;
use crate::thumb::Decoded;

/// SVG 文件大小上限（字节）。
pub const MAX_BYTES: usize = 8 * 1024 * 1024;
/// 自定义长边的范围上限。
pub const MAX_LONG_EDGE: u32 = 16384;

/// 内嵌位图（`data:`）的像素数上限：resvg 按声明的尺寸整幅解码，不受调用方上限约束。
pub const MAX_EMBEDDED_PIXELS: u64 = 32_000_000;
/// 内嵌 SVG（`data:image/svg+xml`）最多嵌套的层数。
pub const MAX_SVG_NESTING: u32 = 4;

thread_local! {
    /// 当前线程正在解析的内嵌 SVG 层数。
    static NESTING: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// 测试用：解析器收到的非 `data:` 地址的次数（先计数再拒）。
#[cfg(test)]
pub(crate) static RESOLVED: AtomicUsize = AtomicUsize::new(0);

/// 系统字体库，进程内只加载一次（约 220 ms），之后共享。
fn system_fonts() -> Arc<fontdb::Database> {
    static FONTS: OnceLock<Arc<fontdb::Database>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut db = fontdb::Database::new();
            db.load_system_fonts();
            Arc::new(db)
        })
        .clone()
}

/// 空字体库：只取尺寸时不需要字体，免得为此加载系统字体。
fn no_fonts() -> Arc<fontdb::Database> {
    static EMPTY: OnceLock<Arc<fontdb::Database>> = OnceLock::new();
    EMPTY
        .get_or_init(|| Arc::new(fontdb::Database::new()))
        .clone()
}

fn options(fonts: Arc<fontdb::Database>) -> usvg::Options<'static> {
    usvg::Options {
        resources_dir: None,
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(resolve_data),
            resolve_string: Box::new(|_, _| {
                #[cfg(test)]
                RESOLVED.fetch_add(1, Ordering::SeqCst);
                None
            }),
        },
        fontdb: fonts,
        ..usvg::Options::default()
    }
}

/// 内嵌层数的计数守卫：离开作用域（含 panic 展开）时减一。
struct NestGuard;

impl NestGuard {
    /// 未到上限时加一并返回守卫，到上限返回 None。
    fn enter() -> Option<NestGuard> {
        NESTING.with(|n| {
            if n.get() >= MAX_SVG_NESTING {
                None
            } else {
                n.set(n.get() + 1);
                Some(NestGuard)
            }
        })
    }
}

impl Drop for NestGuard {
    fn drop(&mut self) {
        NESTING.with(|n| n.set(n.get().saturating_sub(1)));
    }
}

/// 内嵌位图的格式：只认 usvg 默认解析器会接受的四种。
fn raster_kind(bytes: &[u8]) -> Option<image::ImageFormat> {
    use image::ImageFormat as F;
    match image::guess_format(bytes) {
        Ok(f @ (F::Png | F::Jpeg | F::Gif | F::WebP)) => Some(f),
        _ => None,
    }
}

/// 内嵌位图的文件头尺寸不超过 `MAX_EMBEDDED_PIXELS` 才放行；读不出尺寸不放行。
fn raster_ok(bytes: &[u8], format: image::ImageFormat) -> bool {
    image::ImageReader::with_format(std::io::Cursor::new(bytes), format)
        .into_dimensions()
        .is_ok_and(|(w, h)| u64::from(w) * u64::from(h) <= MAX_EMBEDDED_PIXELS)
}

/// `data:` 地址的解析：位图先查尺寸，内嵌 SVG 限制嵌套层数，其余交给 usvg 默认实现。
fn resolve_data(mime: &str, data: Arc<Vec<u8>>, opts: &usvg::Options) -> Option<usvg::ImageKind> {
    let default = usvg::ImageHrefResolver::default_data_resolver();
    let declared = match mime {
        "image/jpg" | "image/jpeg" => Some(image::ImageFormat::Jpeg),
        "image/png" => Some(image::ImageFormat::Png),
        "image/gif" => Some(image::ImageFormat::Gif),
        "image/webp" => Some(image::ImageFormat::WebP),
        "image/svg+xml" => None,
        // 默认实现对 text/plain 先按内容认位图，认不出再当 SVG
        "text/plain" => raster_kind(&data),
        _ => return None,
    };
    match declared {
        Some(format) => {
            // 声明的类型与内容不符时按内容判断尺寸；都读不出就不放行
            let format = raster_kind(&data).unwrap_or(format);
            if !raster_ok(&data, format) {
                return None;
            }
            default(mime, data, opts)
        }
        None => {
            let _guard = NestGuard::enter()?;
            default(mime, data, opts)
        }
    }
}

fn parse(bytes: &[u8], fonts: Arc<fontdb::Database>) -> Result<usvg::Tree, ImagingError> {
    if bytes.len() > MAX_BYTES {
        return Err(ImagingError::Decode("SVG 文件超过 8 MB".into()));
    }
    if !is_svg_text(bytes) {
        return Err(ImagingError::Decode("不是 SVG".into()));
    }
    usvg::Tree::from_data(bytes, &options(fonts)).map_err(|e| ImagingError::Decode(e.to_string()))
}

/// 树的尺寸（根元素的 width / height，没有时取 viewBox，都没有时 100 × 100），向上取整、至少 1。
fn base_size(tree: &usvg::Tree) -> (u32, u32) {
    let s = tree.size();
    let up = |v: f32| (v.ceil() as u32).max(1);
    (up(s.width()), up(s.height()))
}

/// SVG 的“100%”尺寸：根元素声明的宽高（没有时取 viewBox，都没有时 100 × 100），
/// 向上取整、至少为 1。字节超过 8 MB 或不是 SVG → `Decode`。
pub fn size(bytes: &[u8]) -> Result<(u32, u32), ImagingError> {
    parse(bytes, no_fonts()).map(|t| base_size(&t))
}

/// 编辑与批量输出 SVG 时的尺寸选择。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SvgSize {
    /// 按 100% 尺寸的整数倍（1..=4）。
    Scale { scale: u8 },
    /// 长边等于给定像素（1..=16384）。
    LongEdge { px: u32 },
}

impl Default for SvgSize {
    fn default() -> Self {
        SvgSize::Scale { scale: 1 }
    }
}

impl SvgSize {
    /// 校验取值范围（来自前端的反序列化值不可信）。
    pub fn validate(self) -> Result<(), ImagingError> {
        match self {
            SvgSize::Scale { scale } if (1..=4).contains(&scale) => Ok(()),
            SvgSize::Scale { .. } => Err(ImagingError::InvalidParams("SVG 倍率必须在 1 到 4 之间")),
            SvgSize::LongEdge { px } if (1..=MAX_LONG_EDGE).contains(&px) => Ok(()),
            SvgSize::LongEdge { .. } => Err(ImagingError::InvalidParams(
                "SVG 长边必须在 1 到 16384 之间",
            )),
        }
    }

    /// 对应的渲染方式（调用方先 `validate`）。
    pub fn fit(self) -> Fit {
        match self {
            SvgSize::Scale { scale } => Fit::Scale(f32::from(scale)),
            SvgSize::LongEdge { px } => Fit::LongEdge(px),
        }
    }

    /// 由 100% 尺寸算出输出尺寸，与 `render` 的结果一致。
    pub fn dims(self, base: (u32, u32)) -> (u32, u32) {
        match self {
            SvgSize::Scale { scale } => scaled(base, f64::from(scale)),
            SvgSize::LongEdge { px } => long_edge(base, px),
        }
    }
}

/// 渲染方式。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fit {
    /// 按倍率（相对 100% 尺寸）。
    Scale(f32),
    /// 长边等于给定像素。
    LongEdge(u32),
    /// 按 `zoom` 倍渲染画面里的一个矩形；坐标是该倍率下的输出像素。
    Region {
        zoom: f32,
        x: u32,
        y: u32,
        w: u32,
        h: u32,
    },
}

fn clamp_u32(v: f64) -> u32 {
    if v.is_finite() && v > 0.0 {
        v.min(f64::from(u32::MAX)) as u32
    } else {
        0
    }
}

/// 100% 尺寸乘倍率，四舍五入、至少 1。
fn scaled((w, h): (u32, u32), s: f64) -> (u32, u32) {
    let f = |v: u32| clamp_u32((f64::from(v) * s).round()).max(1);
    (f(w), f(h))
}

/// 长边等于 px，另一边按比例四舍五入、至少 1。
fn long_edge((w, h): (u32, u32), px: u32) -> (u32, u32) {
    let long = w.max(h).max(1);
    let f = |v: u32| {
        if v == long {
            px.max(1)
        } else {
            ((u64::from(v) * u64::from(px) + u64::from(long) / 2) / u64::from(long)).max(1) as u32
        }
    };
    (f(w), f(h))
}

/// 栅格化 SVG，返回非预乘 RGBA8；透明背景保留。
/// 输出像素数超过 `max_pixels` → `TooLarge`（在分配画布之前判断）；
/// `Region` 与画面求交为空、倍率无效 → `InvalidParams`。
pub fn render(bytes: &[u8], fit: Fit, max_pixels: u64) -> Result<Decoded, ImagingError> {
    render_tree(&parse(bytes, system_fonts())?, fit, max_pixels)
}

/// 缩略图：只解析一次，长边为 `min(max_edge, 100% 长边)`，不放大。
pub fn render_thumb(bytes: &[u8], max_edge: u32) -> Result<Decoded, ImagingError> {
    let tree = parse(bytes, system_fonts())?;
    let (w, h) = base_size(&tree);
    render_tree(&tree, Fit::LongEdge(max_edge.min(w.max(h))), u64::MAX)
}

fn render_tree(tree: &usvg::Tree, fit: Fit, max_pixels: u64) -> Result<Decoded, ImagingError> {
    let base = base_size(tree);
    let bad_zoom = || ImagingError::InvalidParams("SVG 倍率无效");
    // (缩放倍率, 输出画布尺寸, 画布在整幅画面里的左上角)
    let (scale, (w, h), (ox, oy)) = match fit {
        Fit::Scale(s) => {
            if !(s.is_finite() && s > 0.0) {
                return Err(bad_zoom());
            }
            (f64::from(s), scaled(base, f64::from(s)), (0, 0))
        }
        Fit::LongEdge(px) => {
            if px == 0 {
                return Err(ImagingError::InvalidParams("SVG 长边必须大于 0"));
            }
            let s = f64::from(px) / f64::from(base.0.max(base.1));
            (s, long_edge(base, px), (0, 0))
        }
        Fit::Region { zoom, x, y, w, h } => {
            if !(zoom.is_finite() && zoom > 0.0) {
                return Err(bad_zoom());
            }
            let (fw, fh) = scaled(base, f64::from(zoom));
            let x1 = x.saturating_add(w).min(fw);
            let y1 = y.saturating_add(h).min(fh);
            if x >= x1 || y >= y1 {
                return Err(ImagingError::InvalidParams("区域与画面不相交"));
            }
            (f64::from(zoom), (x1 - x, y1 - y), (x, y))
        }
    };
    if u64::from(w) * u64::from(h) > max_pixels {
        return Err(ImagingError::TooLarge);
    }
    let mut pixmap = Pixmap::new(w, h).ok_or(ImagingError::TooLarge)?;
    let s = scale as f32;
    let transform = Transform::from_row(s, 0.0, 0.0, s, -(ox as f32), -(oy as f32));
    resvg::render(tree, transform, &mut pixmap.as_mut());
    Ok(Decoded {
        width: w,
        height: h,
        rgba: pixmap.take_demultiplied(),
    })
}

/// 内容是否像 SVG：去掉 UTF-8 BOM 与前导 ASCII 空白后以 `<` 开头，
/// 且在前 1024 字节里找得到 `<svg`（区分大小写，后面紧跟空白或 `>`）。
/// 只认 UTF-8 / ASCII 文本。查找范围固定为前 1024 字节，与传入长度无关，
/// 这样只读了文件头的调用方与读了整个文件的调用方结论一致。
pub fn is_svg_text(bytes: &[u8]) -> bool {
    const SCAN: usize = 1024;
    let bytes = &bytes[..bytes.len().min(SCAN)];
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let start = bytes
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(bytes.len());
    let body = &bytes[start..];
    if body.first() != Some(&b'<') {
        return false;
    }
    body.windows(5)
        .any(|w| &w[..4] == b"<svg" && (w[4].is_ascii_whitespace() || w[4] == b'>'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::thumb::make_thumbnail;
    use std::time::{Duration, Instant};

    fn svg(attrs: &str, body: &str) -> Vec<u8> {
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" {attrs}>{body}</svg>"#)
            .into_bytes()
    }
    fn px(d: &Decoded, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * d.width + x) * 4) as usize;
        d.rgba[i..i + 4].try_into().unwrap()
    }
    fn b64(data: &[u8]) -> String {
        const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut s = String::new();
        for c in data.chunks(3) {
            let n = (u32::from(c[0]) << 16)
                | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
                | u32::from(*c.get(2).unwrap_or(&0));
            for k in 0..4 {
                if k <= c.len() {
                    s.push(T[(n >> (18 - 6 * k)) as usize & 63] as char);
                } else {
                    s.push('=');
                }
            }
        }
        s
    }

    #[test]
    fn declared_and_viewbox_size() {
        assert_eq!(
            size(&svg(r#"width="100" height="50""#, "")).unwrap(),
            (100, 50)
        );
        assert_eq!(size(&svg(r#"viewBox="0 0 30 20""#, "")).unwrap(), (30, 20));
        assert_eq!(
            size(&svg(r#"width="10.2" height="5""#, "")).unwrap(),
            (11, 5)
        );
        assert_eq!(size(&svg("", "")).unwrap(), (100, 100));
    }

    const RED_RECT: &str = r#"<rect x="25" y="12.5" width="50" height="25" fill="red"/>"#;

    #[test]
    fn render_scale_and_long_edge() {
        let b = svg(r#"width="100" height="50""#, RED_RECT);
        let d = render(&b, Fit::Scale(2.0), u64::MAX).unwrap();
        assert_eq!((d.width, d.height), (200, 100));
        assert_eq!(px(&d, 100, 50), [255, 0, 0, 255]);
        assert_eq!(px(&d, 2, 2)[3], 0);
        let d = render(&b, Fit::LongEdge(40), u64::MAX).unwrap();
        assert_eq!((d.width, d.height), (40, 20));
        assert_eq!(px(&d, 20, 10), [255, 0, 0, 255]);
        assert_eq!(px(&d, 0, 0)[3], 0);
        // 输出超过上限：不渲染
        assert!(matches!(
            render(&b, Fit::Scale(2.0), 200 * 100 - 1),
            Err(ImagingError::TooLarge)
        ));
    }

    #[test]
    fn decode_and_thumbnail_paths() {
        let b = svg(r#"width="100" height="50""#, RED_RECT);
        let d = crate::thumb::decode_rgba_icc(&b, u64::MAX).unwrap();
        assert_eq!((d.decoded.width, d.decoded.height), (100, 50));
        assert!(d.icc.is_none());
        assert_eq!(px(&d.decoded, 50, 25), [255, 0, 0, 255]);
        assert!(matches!(
            crate::thumb::decode_rgba(&b, 4999),
            Err(ImagingError::TooLarge)
        ));
        // 缩略图不放大到超过 100%
        let t = make_thumbnail(&b, 512).unwrap();
        assert_eq!((t.width, t.height), (100, 50));
        let t = make_thumbnail(&b, 64).unwrap();
        assert_eq!((t.width, t.height), (64, 32));
    }

    #[test]
    fn render_region() {
        let b = svg(
            r#"width="100" height="50""#,
            r##"<circle cx="51" cy="26" r="0.75" fill="#3080c0"/>"##,
        );
        let full = render(&b, Fit::Scale(8.0), u64::MAX).unwrap();
        let fit = Fit::Region {
            zoom: 8.0,
            x: 400,
            y: 200,
            w: 16,
            h: 16,
        };
        let r = render(&b, fit, u64::MAX).unwrap();
        assert_eq!((r.width, r.height), (16, 16));
        let mut opaque = 0;
        for y in 0..16 {
            for x in 0..16 {
                assert_eq!(px(&r, x, y), px(&full, 400 + x, 200 + y), "({x},{y})");
                opaque += usize::from(px(&r, x, y)[3] == 255);
            }
        }
        assert!(opaque > 0);
        // 与画面不相交
        let out = Fit::Region {
            zoom: 8.0,
            x: 800,
            y: 0,
            w: 16,
            h: 16,
        };
        assert!(matches!(
            render(&b, out, u64::MAX),
            Err(ImagingError::InvalidParams(_))
        ));
        // 部分越界：裁到画面内
        let edge = Fit::Region {
            zoom: 8.0,
            x: 790,
            y: 390,
            w: 16,
            h: 16,
        };
        let r = render(&b, edge, u64::MAX).unwrap();
        assert_eq!((r.width, r.height), (10, 10));
    }

    #[test]
    fn external_refs_never_resolved() {
        let green = crate::encode::encode_png_lossless(
            crate::encode::RgbaView {
                width: 1,
                height: 1,
                data: &[0, 255, 0, 255],
            },
            None,
        )
        .unwrap();
        let body = format!(
            r#"<style>@import url(http://x/y.css);</style>
<image x="0" y="0" width="10" height="10" href="http://example.com/a.png"/>
<image x="10" y="0" width="10" height="10" xlink:href="file:///etc/hosts"/>
<image x="20" y="0" width="10" height="10" href="../a.png"/>
<use href="other.svg#x" x="40" y="0"/>
<rect class="imported" x="50" y="0" width="10" height="10" fill="none"/>
<image x="30" y="0" width="10" height="10" image-rendering="pixelated" href="data:image/png;base64,{}"/>"#,
            b64(&green)
        );
        let b = svg(r#"width="60" height="10""#, &body);
        let before = RESOLVED.load(Ordering::SeqCst);
        let d = render(&b, Fit::Scale(1.0), u64::MAX).unwrap();
        assert_eq!(px(&d, 35, 5), [0, 255, 0, 255]);
        // 三个外链图片、外部 <use>、@import 想要样式化的元素：都透明
        for x in [5, 15, 25, 45, 55] {
            assert_eq!(px(&d, x, 5)[3], 0, "x={x}");
        }
        assert!(d.rgba.chunks(4).filter(|p| p[3] > 0).count() == 100);
        assert!(RESOLVED.load(Ordering::SeqCst) >= before + 3);
    }

    fn crc32(data: &[u8]) -> u32 {
        let mut c = !0u32;
        for &b in data {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    (c >> 1) ^ 0xEDB8_8320
                } else {
                    c >> 1
                };
            }
        }
        !c
    }
    fn png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc32(&body).to_be_bytes());
    }

    #[test]
    fn embedded_raster_bomb_is_skipped() {
        // 文件头声明 20000×20000 的 PNG，只有几十字节
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&20000u32.to_be_bytes());
        ihdr.extend_from_slice(&20000u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        png_chunk(&mut png, b"IHDR", &ihdr);
        png_chunk(&mut png, b"IDAT", &[0x78, 0x9c, 0x63, 0, 0, 0, 1, 0, 1]);
        png_chunk(&mut png, b"IEND", &[]);
        let body = format!(
            r#"<rect x="30" y="0" width="10" height="10" fill="red"/>
<image x="0" y="0" width="20" height="20" href="data:image/png;base64,{0}"/>
<image x="0" y="20" width="20" height="20" href="data:text/plain;base64,{0}"/>"#,
            b64(&png)
        );
        let b = svg(r#"width="40" height="40""#, &body);
        render(
            &svg(r#"width="4" height="4""#, ""),
            Fit::Scale(1.0),
            u64::MAX,
        )
        .unwrap();
        let t = Instant::now();
        let d = render(&b, Fit::Scale(1.0), u64::MAX).unwrap();
        assert!(
            t.elapsed() < Duration::from_millis(200),
            "{:?}",
            t.elapsed()
        );
        assert_eq!(px(&d, 35, 5), [255, 0, 0, 255]);
        assert_eq!(px(&d, 10, 10)[3], 0);
        assert_eq!(px(&d, 10, 30)[3], 0);
        // 读不出尺寸的“PNG”也不放行
        let body = format!(
            r#"<image x="0" y="0" width="20" height="20" href="data:image/png;base64,{}"/>"#,
            b64(b"not a png at all")
        );
        let d = render(
            &svg(r#"width="20" height="20""#, &body),
            Fit::Scale(1.0),
            u64::MAX,
        )
        .unwrap();
        assert!(d.rgba.chunks(4).all(|p| p[3] == 0));
    }

    #[test]
    fn nested_svg_depth_is_limited() {
        // 第 k 层在 x = 10k 处画一块绿，再把第 k+1 层按同样大小嵌进来
        const LEVELS: usize = 10;
        let mut inner = String::new();
        for k in (0..=LEVELS).rev() {
            let child = if inner.is_empty() {
                String::new()
            } else {
                format!(
                    r#"<image x="0" y="0" width="110" height="10" href="data:image/svg+xml;base64,{}"/>"#,
                    b64(inner.as_bytes())
                )
            };
            inner = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="110" height="10"><rect x="{}" y="0" width="10" height="10" fill="lime"/>{child}</svg>"#,
                10 * k
            );
        }
        let d = render(inner.as_bytes(), Fit::Scale(1.0), u64::MAX).unwrap();
        assert_eq!((d.width, d.height), (110, 10));
        for k in 0..=LEVELS {
            let a = px(&d, 10 * k as u32 + 5, 5)[3];
            if k <= MAX_SVG_NESTING as usize {
                assert_eq!(a, 255, "level {k}");
            } else {
                assert_eq!(a, 0, "level {k}");
            }
        }
        // 计数在解析后归零，下一次渲染照常
        assert_eq!(NESTING.with(|n| n.get()), 0);
        let d = render(inner.as_bytes(), Fit::Scale(1.0), u64::MAX).unwrap();
        assert_eq!(px(&d, 45, 5)[3], 255);
    }

    #[test]
    fn scripts_and_animation_are_inert() {
        let stat = r#"<rect x="10" y="10" width="30" height="20" fill="blue"/>"#;
        let live = r#"<script>document.querySelector('rect').setAttribute('fill','red')</script>
<rect x="10" y="10" width="30" height="20" fill="blue"><animate attributeName="x" from="10" to="50" dur="1s" repeatCount="indefinite"/></rect>"#;
        let a = render(
            &svg(r#"width="60" height="40""#, stat),
            Fit::Scale(1.0),
            u64::MAX,
        )
        .unwrap();
        let b = render(
            &svg(r#"width="60" height="40""#, live),
            Fit::Scale(1.0),
            u64::MAX,
        )
        .unwrap();
        assert_eq!((a.width, a.height), (b.width, b.height));
        assert!(a.rgba == b.rgba);
    }

    #[test]
    fn huge_declared_size_never_allocates() {
        let b = svg(r#"width="1000000" height="1000000""#, RED_RECT);
        // 先把字体库加载好，计时只算这一次渲染
        render(
            &svg(r#"width="4" height="4""#, ""),
            Fit::Scale(1.0),
            u64::MAX,
        )
        .unwrap();
        let t = Instant::now();
        assert!(matches!(
            render(&b, Fit::Scale(1.0), 100_000_000),
            Err(ImagingError::TooLarge)
        ));
        assert!(t.elapsed() < Duration::from_millis(50), "{:?}", t.elapsed());
        let th = make_thumbnail(&b, 512).unwrap();
        assert_eq!((th.width, th.height), (512, 512));
    }

    #[test]
    fn text_renders_with_fallback_font() {
        let b = svg(
            r#"width="200" height="60""#,
            r#"<text x="10" y="45" font-family="NoSuchFont" font-size="40" fill="black">Hello</text>"#,
        );
        let d = render(&b, Fit::Scale(1.0), u64::MAX).unwrap();
        assert!(d.rgba.chunks(4).any(|p| p[3] > 0));
    }

    #[test]
    fn not_svg_is_error() {
        let html = b"<!DOCTYPE html><html><body>hi</body></html>".to_vec();
        let mut big = svg(r#"width="10" height="10""#, "");
        big.truncate(big.len() - "</svg>".len());
        big.extend(std::iter::repeat_n(b' ', 8 * 1024 * 1024));
        big.extend_from_slice(b"</svg>");
        for b in [html, Vec::new(), big] {
            assert!(size(&b).is_err());
            assert!(render(&b, Fit::Scale(1.0), u64::MAX).is_err());
        }
    }

    #[test]
    fn svg_size_dims_and_serde() {
        assert_eq!(SvgSize::default(), SvgSize::Scale { scale: 1 });
        assert_eq!(SvgSize::Scale { scale: 3 }.dims((10, 5)), (30, 15));
        assert_eq!(SvgSize::LongEdge { px: 40 }.dims((100, 50)), (40, 20));
        assert_eq!(SvgSize::LongEdge { px: 40 }.dims((50, 100)), (20, 40));
        assert_eq!(SvgSize::LongEdge { px: 2 }.dims((1000, 1)), (2, 1));
        let v: SvgSize = serde_json::from_str(r#"{"kind":"longEdge","px":300}"#).unwrap();
        assert_eq!(v, SvgSize::LongEdge { px: 300 });
        assert_eq!(
            serde_json::to_string(&SvgSize::Scale { scale: 2 }).unwrap(),
            r#"{"kind":"scale","scale":2}"#
        );
        assert!(SvgSize::Scale { scale: 4 }.validate().is_ok());
        assert!(SvgSize::Scale { scale: 0 }.validate().is_err());
        assert!(SvgSize::Scale { scale: 5 }.validate().is_err());
        assert!(SvgSize::LongEdge { px: 16384 }.validate().is_ok());
        assert!(SvgSize::LongEdge { px: 0 }.validate().is_err());
        assert!(SvgSize::LongEdge { px: 16385 }.validate().is_err());
    }
}
