//! 单张图片的显示尺寸与详情。只读文件头（容器里图像数据之前的部分与 EXIF），不解码像素。
//!
//! EXIF 方向的适用范围与缩略图管线（glance-imaging 经 `image` 解码器）一致：
//! JPEG 的 APP1、PNG 的 eXIf 块（须在 IDAT 之前）、WebP 的 EXIF 块；GIF、BMP 没有方向。
//! TIFF 用第一页 IFD 的方向标签；TGA、PSD 只看文件头；SVG 由 `resvg` 解析出尺寸（不渲染）。

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use exif::{Exif, In, Tag, Value};
use serde::Serialize;

use glance_imaging::SrcFormat;
use glance_imaging::heif::HeifKind;
use glance_syscodec::Kind;

use super::gps;
use super::registry::{FileId, Registry};
use super::scan::stamp_of;
use super::source::read_image;
use crate::decode::{DecodeError, Decoder};
use crate::search::model::Fmt;

/// 单张图片的详情，供信息面板显示。
///
/// `path` 是完整路径，只用于显示：这是“前端只见 FileId”的明确例外（另一处是
/// `RootInfo.path`），前端不得拿它访问文件。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageDetails {
    pub path: String,
    pub mtime_ms: i64,
    /// "RGB" "RGBA" "Gray" "GrayA" "Indexed"，读不出为 None。
    pub color: Option<String>,
    pub bit_depth: Option<u8>,
    pub has_alpha: Option<bool>,
    /// PNG pHYs、JPEG JFIF 密度、BMP 像素密度或 EXIF 分辨率；没有则 None。
    pub dpi: Option<(f64, f64)>,
    /// GIF 多帧、APNG、动态 WebP。
    pub animated: bool,
    /// SVG：没有像素意义上的色彩模式、位深与 DPI。
    pub vector: bool,
    /// TIFF 第一页之后还有页（只显示第一页）。
    pub multi_page: bool,
    /// 按 [`EXIF_KEYS`] 的顺序，只含存在的项。
    pub exif: Vec<ExifItem>,
    /// 拍摄位置；没有或读不出为 None。
    pub gps: Option<GpsInfo>,
    /// AI 生图信息（提示词等）；没有或读不出为 None（序列化时省略）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ai: Option<glance_imaging::AiInfo>,
}

/// PNG 文本块：总共最多读这么多字节的正文、最多这么多个块；检查的块头总数也有上限。
const AI_PNG_TEXT_TOTAL: u64 = 4 * glance_imaging::aiinfo::MAX_TEXT as u64;
const AI_PNG_TEXT_CHUNKS: usize = 64;
const AI_PNG_CHUNK_HEADERS: usize = 100_000;

fn crc32(bytes: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in bytes {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

/// 按块跳读 PNG：只读 `tEXt` / `zTXt` / `iTXt` 的正文（含 IDAT 之后的），其余块读完块头就 seek 过去，
/// 文件多大都只花有限的读取。拼成“签名 + IHDR + 文本块 + 空 IDAT + IEND”的最小 PNG 交给
/// `aiinfo::read`（解析仍只在那里）。不是 PNG、没有文本块返回 None。
fn png_text_stream(r: &mut (impl Read + Seek)) -> Option<Vec<u8>> {
    const SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    let mut sig = [0u8; 8];
    r.read_exact(&mut sig).ok()?;
    if &sig != SIG {
        return None;
    }
    let mut ihdr: Option<Vec<u8>> = None;
    let mut texts: Vec<u8> = Vec::new();
    let (mut n_text, mut total) = (0usize, 0u64);
    for _ in 0..AI_PNG_CHUNK_HEADERS {
        let mut h = [0u8; 8];
        if r.read_exact(&mut h).is_err() {
            break;
        }
        let len = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as u64;
        let kind = [h[4], h[5], h[6], h[7]];
        let keep = match &kind {
            b"IHDR" => ihdr.is_none() && len == 13,
            b"tEXt" | b"zTXt" | b"iTXt" => {
                len <= glance_imaging::aiinfo::MAX_TEXT as u64
                    && n_text < AI_PNG_TEXT_CHUNKS
                    && total + len <= AI_PNG_TEXT_TOTAL
            }
            _ => false,
        };
        if keep {
            let mut chunk = h.to_vec();
            let mut body = vec![0u8; len as usize + 4]; // 正文 + CRC
            r.read_exact(&mut body).ok()?;
            chunk.extend(body);
            if &kind == b"IHDR" {
                ihdr = Some(chunk);
            } else {
                n_text += 1;
                total += len;
                texts.extend(chunk);
            }
        } else {
            if &kind == b"IEND" {
                break;
            }
            r.seek(SeekFrom::Current(len as i64 + 4)).ok()?;
        }
    }
    if texts.is_empty() {
        return None;
    }
    let mut out = SIG.to_vec();
    out.extend(ihdr?);
    out.extend(texts);
    // 空 IDAT 让解码器在此停下读完信息块
    out.extend(0u32.to_be_bytes());
    out.extend(b"IDAT");
    out.extend(crc32(b"IDAT").to_be_bytes());
    Some(out)
}

/// JPEG / WebP：用文件头已读出的 EXIF（TIFF 部分）包成最小 JPEG 交给 `aiinfo::read`。
fn exif_as_jpeg(tiff: &[u8]) -> Option<Vec<u8>> {
    let len = u16::try_from(tiff.len() + 6 + 2).ok()?;
    let mut out = vec![0xFF, 0xD8, 0xFF, 0xE1];
    out.extend(len.to_be_bytes());
    out.extend(b"Exif\0\0");
    out.extend(tiff);
    out.extend([0xFF, 0xD9]);
    Some(out)
}

/// 详情面板用：读 AI 生图信息。PNG 按块跳读文件，其余用文件头已读出的 EXIF，不整读文件。
fn ai_info_of(path: &Path, head: &Head) -> Option<glance_imaging::AiInfo> {
    let bytes = File::open(path)
        .ok()
        .and_then(|f| png_text_stream(&mut BufReader::new(f)))
        .or_else(|| head.exif.as_deref().and_then(exif_as_jpeg))?;
    glance_imaging::aiinfo::read(&bytes) // 自带 catch_unwind
}

/// 详情里显示的拍摄位置（已格式化）。
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpsInfo {
    pub coords: String,
    pub altitude: Option<String>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct ExifItem {
    pub key: String,
    pub value: String,
}

/// EXIF 项的键与固定顺序。
pub const EXIF_KEYS: [&str; 8] = [
    "make",
    "model",
    "lens",
    "dateTime",
    "exposure",
    "fNumber",
    "iso",
    "focalLength",
];

/// 容器里嵌入的 EXIF 块的上限；超过视为损坏，不读。
const MAX_EXIF: u64 = 1 << 20;

/// 带缓冲的读源：文件或内存里的字节。
type Src<R> = BufReader<R>;

/// 按内容认格式时读的文件头长度。
const HEAD_LEN: u64 = 1024;
/// SVG 文件的上限；超过视为损坏，不解析（与 `svg::size` 一致）。
const SVG_MAX: u64 = 8 << 20;

// 测试用：让新格式的头部解析处 panic，验证调用方兜得住。只在测试构建里有。
#[cfg(test)]
thread_local! {
    static FORCE_PANIC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// 在当前线程上打开 [`panic_point`]，离开作用域时关上。
#[cfg(test)]
pub(crate) struct ForcePanic;

#[cfg(test)]
impl ForcePanic {
    pub(crate) fn arm() -> Self {
        FORCE_PANIC.with(|f| f.set(true));
        ForcePanic
    }
}

#[cfg(test)]
impl Drop for ForcePanic {
    fn drop(&mut self) {
        FORCE_PANIC.with(|f| f.set(false));
    }
}

/// 新格式交给第三方解析库之前的注入点；正式构建里是空函数。
#[inline]
fn panic_point() {
    #[cfg(test)]
    if FORCE_PANIC.with(|f| f.get()) {
        panic!("测试注入的 panic");
    }
}

/// 文件头里读出的元数据：显示尺寸与拍摄时间。
#[derive(Debug, Default, PartialEq)]
pub struct FileMeta {
    pub dims: Option<(u32, u32)>,
    /// 拍摄时间：EXIF 里的墙上时间按 UTC 换算成毫秒，不换时区（设计里约定按“当地墙上时间”显示）。
    pub shot_ms: Option<i64>,
}

/// 显示尺寸：文件头里的宽高，带 EXIF 方向 5–8（转 90°）时交换宽高。读不出返回 None。
/// 只读文件头，不解码（SVG 例外：读整个文件解析出尺寸，至多 8 MB，不渲染）。
/// 目录会话线程与监听线程都会调：解析库万一 panic 也只当读不出，不展开到调用方。
pub fn display_size(path: &Path) -> Option<(u32, u32)> {
    file_meta(path).dims
}

/// 显示尺寸与拍摄时间（JPEG / PNG / WebP / HEIF / AVIF 的 EXIF），同一次读文件头取得。
/// 其余格式只有尺寸。panic 时整体当作读不出。
pub fn file_meta(path: &Path) -> FileMeta {
    catch_unwind(AssertUnwindSafe(|| file_meta_unguarded(path))).unwrap_or_default()
}

fn file_meta_unguarded(path: &Path) -> FileMeta {
    file_meta_inner(path).unwrap_or_default()
}

fn only_dims(dims: Option<(u32, u32)>) -> Option<FileMeta> {
    Some(FileMeta {
        dims,
        shot_ms: None,
    })
}

/// 同 [`file_meta`]，但读内存里的字节（可以只是文件开头一段；`file_len` 是文件的真实长度）。
/// 要读到前缀之外才能得到的项（如放在文件尾的 TIFF 目录、SVG 超过前缀）当作读不出。
pub(crate) fn file_meta_bytes(bytes: &[u8], file_len: u64) -> FileMeta {
    catch_unwind(AssertUnwindSafe(|| {
        file_meta_reader(BufReader::new(std::io::Cursor::new(bytes)), file_len).unwrap_or_default()
    }))
    .unwrap_or_default()
}

fn file_meta_inner(path: &Path) -> Option<FileMeta> {
    let file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    file_meta_reader(BufReader::new(file), len)
}

fn file_meta_reader(mut r: Src<impl Read + Seek>, len: u64) -> Option<FileMeta> {
    // HEIF 的宽高来自 ispe，只按 irot 转正；EXIF 方向不再参与（设计 4.3）
    if starts_with_ftyp(&mut r) {
        let info = glance_imaging::heif::parse(&mut r)?;
        let shot_ms = info
            .exif
            .and_then(|(off, len)| {
                r.seek(SeekFrom::Start(off)).ok()?;
                read_vec(&mut r, len)
            })
            .and_then(|b| parse_exif(&b))
            .and_then(|e| shot_ms(&e));
        return Some(FileMeta {
            dims: Some(info.display_dims()),
            shot_ms,
        });
    }
    let peek = peek_head(&mut r)?;
    match glance_imaging::src_format_of(&peek) {
        // 方向 5 到 8 交换宽高，与 `image` 的转正一致
        Some(SrcFormat::Tiff) => {
            panic_point();
            return only_dims(glance_imaging::tiffhead::read(&mut r).map(|t| t.display_dims()));
        }
        // 存储方向不影响宽高
        Some(SrcFormat::Tga) => {
            panic_point();
            return only_dims(tga_of(&peek).map(|t| (t.width, t.height)));
        }
        Some(SrcFormat::Psd) => {
            // 目录扫描对每张图都要调：只看文件头，不读资源段
            panic_point();
            return only_dims(glance_imaging::psd::dims(&peek));
        }
        Some(SrcFormat::Svg) => {
            if len > SVG_MAX {
                return None;
            }
            let mut bytes = Vec::new();
            r.take(SVG_MAX + 1).read_to_end(&mut bytes).ok()?;
            panic_point();
            return only_dims(glance_imaging::svg::size(&bytes).ok());
        }
        Some(
            SrcFormat::Png
            | SrcFormat::Jpeg
            | SrcFormat::Webp
            | SrcFormat::Gif
            | SrcFormat::Bmp
            | SrcFormat::Heif
            | SrcFormat::Avif,
        )
        | None => {}
    }
    let size = imagesize::reader_size(&mut r).ok()?;
    let (w, h) = (size.width as u32, size.height as u32);
    // 回到开头；seek_relative 在缓冲区内移动时不丢弃已读的数据
    let pos = r.stream_position().ok()?;
    r.seek_relative(-(pos as i64)).ok()?;
    let exif = probe(&mut r).exif.as_deref().and_then(parse_exif);
    let turned = exif
        .as_ref()
        .and_then(|e| uint(e, Tag::Orientation))
        .is_some_and(|o| (5..=8).contains(&o));
    Some(FileMeta {
        dims: Some(if turned { (h, w) } else { (w, h) }),
        shot_ms: exif.as_ref().and_then(shot_ms),
    })
}

/// 拍摄时间：DateTimeOriginal，不合法（含全 0）时退回 DateTime。亚秒只配 DateTimeOriginal，
/// 取前三位数字当毫秒。
fn shot_ms(exif: &Exif) -> Option<i64> {
    if let Some(s) = ascii_raw(exif, Tag::DateTimeOriginal)
        && let Some((y, mo, d, h, mi, sec)) = parse_stamp(&s)
    {
        let ms = ascii_raw(exif, Tag::SubSecTimeOriginal)
            .map(|s| subsec_ms(&s))
            .unwrap_or(0);
        if let Some(v) = wall_ms(y, mo, d, h, mi, sec, ms) {
            return Some(v);
        }
    }
    let s = ascii_raw(exif, Tag::DateTime)?;
    let (y, mo, d, h, mi, sec) = parse_stamp(&s)?;
    wall_ms(y, mo, d, h, mi, sec, 0)
}

/// ASCII 字段的第一段，只去尾部的 NUL。
fn ascii_raw(exif: &Exif, tag: Tag) -> Option<Vec<u8>> {
    let Value::Ascii(parts) = field(exif, tag)? else {
        return None;
    };
    let mut v = parts.first()?.clone();
    while v.last() == Some(&0) {
        v.pop();
    }
    Some(v)
}

/// `YYYY:MM:DD HH:MM:SS`：恰好 19 字节，分隔符位置固定，其余全是 ASCII 数字。
fn parse_stamp(b: &[u8]) -> Option<(i64, u32, u32, u32, u32, u32)> {
    if b.len() != 19 {
        return None;
    }
    for (i, &c) in b.iter().enumerate() {
        let ok = match i {
            4 | 7 | 13 | 16 => c == b':',
            10 => c == b' ',
            _ => c.is_ascii_digit(),
        };
        if !ok {
            return None;
        }
    }
    let n = |a: usize, z: usize| {
        b[a..z]
            .iter()
            .fold(0u32, |acc, &c| acc * 10 + u32::from(c - b'0'))
    };
    Some((
        i64::from(n(0, 4)),
        n(5, 7),
        n(8, 10),
        n(11, 13),
        n(14, 16),
        n(17, 19),
    ))
}

/// 亚秒字符串的前三位数字当毫秒（不足三位按小数补零："25" 为 250）；不是数字当 0。
fn subsec_ms(b: &[u8]) -> u32 {
    let digits: Vec<u32> = b
        .iter()
        .take(3)
        .map_while(|c| c.is_ascii_digit().then(|| u32::from(c - b'0')))
        .collect();
    if digits.len() != b.len().min(3) {
        return 0;
    }
    digits
        .iter()
        .chain([0, 0, 0].iter())
        .take(3)
        .fold(0, |acc, d| acc * 10 + d)
}

/// 墙上时间（不带时区）按 UTC 换算成自 1970-01-01 起的毫秒。年份限 1970 到 9999，其余字段校验范围。
fn wall_ms(y: i64, mo: u32, d: u32, h: u32, mi: u32, s: u32, ms: u32) -> Option<i64> {
    if !(1970..=9999).contains(&y) || !(1..=12).contains(&mo) || h > 23 || mi > 59 || s > 59 {
        return None;
    }
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let dim = match mo {
        2 => 28 + u32::from(leap),
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if d < 1 || d > dim {
        return None;
    }
    // days-from-civil（以 3 月为年首）
    let yy = if mo <= 2 { y - 1 } else { y };
    let era = yy.div_euclid(400);
    let yoe = yy - era * 400;
    let mp = i64::from((mo + 9) % 12);
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(
        ((days * 24 + i64::from(h)) * 60 + i64::from(mi)) * 60_000
            + i64::from(s) * 1000
            + i64::from(ms),
    )
}

/// 图片文件内容（已读进内存的整份字节）里嵌入的原始 EXIF：TIFF 结构（以 `II` / `MM` 开头，
/// 不含 JPEG 的 `Exif\0\0` 前缀）。没有、读不出或不是 TIFF 结构时返回 None。只看文件头，不解码。
/// 与像素出自同一份字节，免得两次读文件之间文件被换掉。
pub fn exif_blob(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut r = BufReader::new(std::io::Cursor::new(bytes));
    catch_unwind(AssertUnwindSafe(|| probe(&mut r)))
        .ok()?
        .exif
        .filter(|b| b.starts_with(b"II*\0") || b.starts_with(b"MM\0*"))
}

/// 读文件头；解析库万一 panic，各项当作读不出。
fn read_head(r: &mut Src<impl Read + Seek>) -> Head {
    catch_unwind(AssertUnwindSafe(|| {
        let mut head = probe(r);
        if head.gif {
            let _ = gif_frames(r, &mut head);
        }
        head
    }))
    .unwrap_or_default()
}

/// 建索引用的文件头信息：格式与几个标志位，另有相机名。
#[derive(Debug, Default, PartialEq)]
pub(crate) struct HeadFlags {
    /// 按内容认出的格式；HEIC 与 HEIF 在这里都记作 `Heic`，要区分的调用方再看扩展名。
    pub fmt: Option<Fmt>,
    pub alpha: bool,
    pub animated: bool,
    pub multipage: bool,
    pub vector: bool,
    pub gps: bool,
    /// EXIF 的相机型号；型号不以厂商名开头时前面带上厂商名。
    pub camera: Option<String>,
}

/// 从内存里的整个文件读出 [`HeadFlags`]（与 `image_details` 同一套读法）。万一 panic 各项当作读不出。
pub(crate) fn head_flags(bytes: &[u8]) -> HeadFlags {
    let fmt = glance_imaging::src_format_of(bytes).map(|f| match f {
        SrcFormat::Jpeg => Fmt::Jpeg,
        SrcFormat::Png => Fmt::Png,
        SrcFormat::Webp => Fmt::Webp,
        SrcFormat::Gif => Fmt::Gif,
        SrcFormat::Bmp => Fmt::Bmp,
        SrcFormat::Heif => Fmt::Heic,
        SrcFormat::Avif => Fmt::Avif,
        SrcFormat::Svg => Fmt::Svg,
        SrcFormat::Tga => Fmt::Tga,
        SrcFormat::Tiff => Fmt::Tiff,
        SrcFormat::Psd => Fmt::Psd,
    });
    let head = read_head(&mut BufReader::new(std::io::Cursor::new(bytes)));
    let exif = head.exif.as_deref().and_then(parse_exif);
    let gps = exif.as_ref().is_some_and(|e| {
        catch_unwind(AssertUnwindSafe(|| gps::read(e)))
            .ok()
            .flatten()
            .is_some()
    });
    let camera = exif.as_ref().and_then(|e| {
        let model = ascii(e, Tag::Model)?;
        let model = model.trim();
        if model.is_empty() {
            return None;
        }
        let make = ascii(e, Tag::Make).unwrap_or_default();
        let make = make.trim();
        let has_make = make.is_empty() || model.to_lowercase().starts_with(&make.to_lowercase());
        Some(if has_make {
            model.to_string()
        } else {
            format!("{make} {model}")
        })
    });
    HeadFlags {
        fmt,
        alpha: head.has_alpha == Some(true),
        animated: head.animated,
        multipage: head.multi_page,
        vector: head.vector,
        gps,
        camera,
    }
}

/// 文件不存在（或读不出元数据）返回 None；格式认不出时各项为 None。
pub fn image_details(path: &Path) -> Option<ImageDetails> {
    details_inner(path, false)
}

/// 详情面板用：在 [`image_details`] 之上多读 AI 生图信息。批量与编辑不走这里。
pub fn image_details_with_ai(path: &Path) -> Option<ImageDetails> {
    details_inner(path, true)
}

fn details_inner(path: &Path, want_ai: bool) -> Option<ImageDetails> {
    let stamp = stamp_of(path)?;
    let head = match File::open(path) {
        Ok(file) => read_head(&mut BufReader::new(file)),
        Err(_) => Head::default(),
    };
    let ai = if want_ai {
        ai_info_of(path, &head)
    } else {
        None
    };
    let exif = head.exif.as_deref().and_then(parse_exif);
    let dpi = head.dpi.or_else(|| exif.as_ref().and_then(exif_dpi));
    // gps::read 万一 panic，当作没有位置
    let gps = exif
        .as_ref()
        .and_then(|e| {
            catch_unwind(AssertUnwindSafe(|| gps::read(e)))
                .ok()
                .flatten()
        })
        .map(|g| GpsInfo {
            coords: gps::coords_text(&g),
            altitude: gps::altitude_text(&g),
        });
    Some(ImageDetails {
        path: path.to_string_lossy().into_owned(),
        mtime_ms: stamp.mtime_ms,
        color: head.color.map(str::to_owned),
        bit_depth: head.bit_depth,
        has_alpha: head.has_alpha,
        dpi,
        animated: head.animated,
        vector: head.vector,
        multi_page: head.multi_page,
        exif: exif.as_ref().map(exif_items).unwrap_or_default(),
        gps,
        ai,
    })
}

/// 读文件头里的拍摄位置，供“复制坐标”等命令用。读不出、文件不在、解析库 panic 都返回 None。
pub fn gps_of(path: &Path) -> Option<gps::Gps> {
    let file = File::open(path).ok()?;
    let mut r = BufReader::new(file);
    catch_unwind(AssertUnwindSafe(|| {
        let head = probe(&mut r);
        let exif = head.exif.as_deref().and_then(parse_exif)?;
        gps::read(&exif)
    }))
    .ok()
    .flatten()
}

/// 由 ID 经登记表换算路径后取详情；ID 未登记或文件不在了返回 Err。
pub fn details_by_id(registry: &Registry, id: FileId) -> Result<ImageDetails, String> {
    let path = registry
        .path(id)
        .ok_or_else(|| format!("unknown file id: {}", id.0))?;
    image_details_with_ai(&path).ok_or_else(|| format!("file not readable: {}", id.0))
}

/// 一张图加载失败后的原因：系统解码组件缺失、确实读不出来，或者其实能读（之前的失败是一时的）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ImageStatus {
    Ok,
    NoCodec,
    /// 文件本身没有可显示的预览（没有合成图的 PSD）。
    NoPreview,
    Broken,
}

/// TIFF 是否多页，见 [`glance_imaging::tiffhead::tiff_multi_page`]（编辑会话据此决定能否覆盖）。
pub use glance_imaging::tiffhead::tiff_multi_page;

/// 判断一张加载失败的图为什么失败。文件头是 HEIF / AVIF 且组件已知缺失 → NoCodec（不再试解）；
/// 否则经 [`read_image`] 读出后试解一次（长边 64）：NoCodec → NoCodec（并记下缺失），
/// NoPreview → NoPreview，其他错误（含读出的内容不成形、解码 panic）→ Broken，成功 → Ok（之前的失败是一时的）。
/// 文件读不了 → Err。读文件与解码在调用方线程上，调用方不得是主线程。
pub fn image_status(path: &Path, decoder: &Decoder) -> Result<ImageStatus, String> {
    // ftyp 的兼容品牌可能较长，与批量的文件头读同样多。
    let mut head = Vec::with_capacity(HEAD_LEN as usize);
    File::open(path)
        .and_then(|f| f.take(HEAD_LEN).read_to_end(&mut head))
        .map_err(|e| e.to_string())?;
    if let Some(kind) = glance_imaging::heif::sniff(&head) {
        let kind = match kind {
            HeifKind::Heic => Kind::Heif,
            HeifKind::Avif => Kind::Avif,
        };
        if decoder.codecs.missing(kind) == Some(true) {
            return Ok(ImageStatus::NoCodec);
        }
    }
    let bytes = match read_image(path) {
        Ok(b) => b.bytes,
        // PSD 精简读取失败：内容不成形
        Err(e) if e.kind() == io::ErrorKind::InvalidData => return Ok(ImageStatus::Broken),
        Err(e) => return Err(e.to_string()),
    };
    // 解码库万一 panic，也只算这张图损坏
    let tried = catch_unwind(AssertUnwindSafe(|| decoder.thumbnail(&bytes, 64)));
    Ok(match tried {
        Ok(Ok(_)) => ImageStatus::Ok,
        Ok(Err(DecodeError::NoCodec)) => ImageStatus::NoCodec,
        Ok(Err(DecodeError::NoPreview)) => ImageStatus::NoPreview,
        Ok(Err(DecodeError::Decode | DecodeError::TooLarge)) | Err(_) => ImageStatus::Broken,
    })
}

/// 由 ID 经登记表换算路径后判断；ID 未登记或文件读不了返回 Err。
pub fn image_status_by_id(
    registry: &Registry,
    id: FileId,
    decoder: &Decoder,
) -> Result<ImageStatus, String> {
    let path = registry
        .path(id)
        .ok_or_else(|| format!("unknown file id: {}", id.0))?;
    image_status(&path, decoder)
}

/// 对比篮里的一项：只有名字与所在目录的名字（最后一段），不含路径。
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BasketEntry {
    pub id: u32,
    pub name: String,
    pub dir_name: String,
    pub size: u64,
    pub mtime_ms: f64,
    pub w: Option<u32>,
    pub h: Option<u32>,
}

/// 按 ID 核对一个文件当前的状态；未登记、文件不在或不是普通文件返回 None。
/// 宽高取 [`display_size`]（已按 EXIF 方向换算），读不出为 None。
pub fn basket_entry(registry: &Registry, id: FileId) -> Option<BasketEntry> {
    let mut e = basket_entry_meta(registry, id)?;
    let dims = display_size(&registry.path(id)?);
    e.w = dims.map(|d| d.0);
    e.h = dims.map(|d| d.1);
    Some(e)
}

/// 同 [`basket_entry`]，但不读图片头：`w` / `h` 恒为 None（启动恢复时省 IO）。
pub fn basket_entry_meta(registry: &Registry, id: FileId) -> Option<BasketEntry> {
    let path = registry.path(id)?;
    if !std::fs::metadata(&path).ok()?.is_file() {
        return None;
    }
    let stamp = stamp_of(&path)?;
    let name_of = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned());
    Some(BasketEntry {
        id: id.0,
        name: name_of(&path)?,
        dir_name: path.parent().and_then(name_of).unwrap_or_default(),
        size: stamp.size,
        mtime_ms: stamp.mtime_ms as f64,
        w: None,
        h: None,
    })
}

/// 从文件头读到的信息。
#[derive(Default)]
struct Head {
    exif: Option<Vec<u8>>,
    color: Option<&'static str>,
    bit_depth: Option<u8>,
    has_alpha: Option<bool>,
    dpi: Option<(f64, f64)>,
    animated: bool,
    /// GIF：已读到全局颜色表之后，帧要另走 [`gif_frames`]。
    gif: bool,
    /// SVG。
    vector: bool,
    /// TIFF 第一页之后还有页。
    multi_page: bool,
}

/// 按内容分派（读源须在开头）。只读到图像数据之前（JPEG 的 SOS、PNG 的 IDAT），WebP 跳着走完各块；
/// TIFF 只读第一页 IFD，PSD 只读到图层段开头，TGA 只看 18 字节文件头，SVG 不读。
fn probe(r: &mut Src<impl Read + Seek>) -> Head {
    let mut head = Head::default();
    if starts_with_ftyp(r) {
        heif_head(r, &mut head);
        return head;
    }
    let Some(peek) = peek_head(r) else {
        return head;
    };
    match glance_imaging::src_format_of(&peek) {
        Some(SrcFormat::Tiff) => {
            panic_point();
            tiff_head(r, &mut head);
        }
        Some(SrcFormat::Psd) => {
            panic_point();
            let _ = psd_head(r, &mut head);
        }
        Some(SrcFormat::Tga) => {
            panic_point();
            if let Some(t) = tga_of(&peek) {
                head.color = Some(t.color);
                head.bit_depth = Some(t.depth);
                head.has_alpha = Some(t.has_alpha);
            }
        }
        // 矢量图：色彩模式、位深、DPI 都不适用
        Some(SrcFormat::Svg) => {
            panic_point();
            head.vector = true;
        }
        Some(
            SrcFormat::Png
            | SrcFormat::Jpeg
            | SrcFormat::Webp
            | SrcFormat::Gif
            | SrcFormat::Bmp
            | SrcFormat::Heif
            | SrcFormat::Avif,
        )
        | None => probe_by_signature(r, &mut head),
    }
    head
}

/// PNG / JPEG / WebP / GIF / BMP：按 4 字节签名分派。
fn probe_by_signature(r: &mut Src<impl Read + Seek>, head: &mut Head) {
    let Some(sig) = read_arr::<4>(r) else {
        return;
    };
    match sig {
        [0xFF, 0xD8, ..] => {
            let _ = jpeg_head(r, head);
        }
        [0x89, b'P', b'N', b'G'] => {
            let _ = png_head(r, head);
        }
        [b'R', b'I', b'F', b'F'] => {
            let _ = webp_head(r, head);
        }
        [b'G', b'I', b'F', b'8'] => {
            let _ = gif_head(r, head);
        }
        [b'B', b'M', ..] => {
            let _ = bmp_head(r, head);
        }
        _ => {}
    }
}

/// 第 4 到 8 字节是 `ftyp`（只看缓冲区，不移动读位置）。
fn starts_with_ftyp(r: &mut Src<impl Read + Seek>) -> bool {
    r.fill_buf()
        .is_ok_and(|b| b.len() >= 8 && &b[4..8] == b"ftyp")
}

/// 读至多 [`HEAD_LEN`] 字节文件头，再退回原处（在缓冲区内移动，不丢已读的数据）。
fn peek_head(r: &mut Src<impl Read + Seek>) -> Option<Vec<u8>> {
    let mut peek = Vec::with_capacity(HEAD_LEN as usize);
    r.by_ref().take(HEAD_LEN).read_to_end(&mut peek).ok()?;
    r.seek_relative(-(peek.len() as i64)).ok()?;
    Some(peek)
}

/// TGA 的 18 字节文件头。
fn tga_of(peek: &[u8]) -> Option<glance_imaging::tga::TgaHead> {
    Some(glance_imaging::tga::head(peek.get(..18)?.try_into().ok()?))
}

/// TIFF：第一页 IFD 的色彩模式、位深、透明与 DPI，另看是否多页。
fn tiff_head(r: &mut Src<impl Read + Seek>, head: &mut Head) {
    if let Some(t) = glance_imaging::tiffhead::read(&mut *r) {
        head.color = t.color;
        head.bit_depth = t.bit_depth;
        head.has_alpha = Some(t.has_alpha);
        head.dpi = t.dpi;
    }
    head.multi_page = tiff_multi_page(r).unwrap_or(false);
}

/// PSD：文件头与图层段开头（读不到时透明为 None）。
fn psd_head(r: &mut Src<impl Read + Seek>, head: &mut Head) -> Option<()> {
    let len = r.seek(SeekFrom::End(0)).ok()?;
    let info = glance_imaging::psd::probe(r, len)?;
    head.color = Some(info.mode.label());
    head.bit_depth = u8::try_from(info.depth).ok();
    head.has_alpha = info.has_alpha;
    Some(())
}

/// HEIC / HEIF / AVIF：宽高之外的信息都在 `meta` 里，EXIF 块按 `iloc` 给的位置读。
fn heif_head(r: &mut Src<impl Read + Seek>, head: &mut Head) {
    let Some(info) = glance_imaging::heif::parse(r) else {
        return;
    };
    head.color = Some(if info.has_alpha { "RGBA" } else { "RGB" });
    head.bit_depth = info.bit_depth;
    head.has_alpha = Some(info.has_alpha);
    head.animated = info.animated;
    head.exif = info.exif.and_then(|(off, len)| {
        r.seek(SeekFrom::Start(off)).ok()?;
        read_vec(r, len)
    });
}

fn read_arr<const N: usize>(r: &mut Src<impl Read + Seek>) -> Option<[u8; N]> {
    let mut buf = [0u8; N];
    r.read_exact(&mut buf).ok()?;
    Some(buf)
}

fn read_vec(r: &mut Src<impl Read + Seek>, len: u64) -> Option<Vec<u8>> {
    if len > MAX_EXIF {
        return None;
    }
    let mut buf = Vec::new();
    r.take(len).read_to_end(&mut buf).ok()?;
    (buf.len() as u64 == len).then_some(buf)
}

fn skip(r: &mut Src<impl Read + Seek>, len: u64) -> Option<()> {
    r.seek_relative(i64::try_from(len).ok()?).ok()
}

fn u16_be(b: &[u8]) -> u16 {
    u16::from_be_bytes([b[0], b[1]])
}

fn u32_be(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

fn u32_le(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

/// 每米像素数 → 每英寸。
fn ppm_to_dpi(x: u32, y: u32) -> Option<(f64, f64)> {
    (x > 0 && y > 0).then(|| (f64::from(x) * 0.0254, f64::from(y) * 0.0254))
}

/// JPEG：逐段走到 SOS。取第一个 EXIF APP1、JFIF 密度与 SOF 里的位深和分量数。
/// 调用时已读过 4 个字节（SOI 和下一个标记）。
fn jpeg_head(r: &mut Src<impl Read + Seek>, head: &mut Head) -> Option<()> {
    r.seek_relative(-2).ok()?;
    head.has_alpha = Some(false);
    loop {
        let [ff, mut code] = read_arr::<2>(r)?;
        if ff != 0xFF {
            return None;
        }
        while code == 0xFF {
            code = read_arr::<1>(r)?[0];
        }
        match code {
            0x01 | 0xD0..=0xD7 => continue,
            0xD9 | 0xDA => return Some(()),
            _ => {}
        }
        let len = u64::from(u16_be(&read_arr::<2>(r)?)).checked_sub(2)?;
        match code {
            0xE1 if head.exif.is_none() && len >= 6 => {
                if read_arr::<6>(r)? == *b"Exif\0\0" {
                    head.exif = Some(read_vec(r, len - 6)?);
                } else {
                    skip(r, len - 6)?;
                }
            }
            0xE0 if len >= 12 => {
                let app0 = read_arr::<12>(r)?;
                if app0[..5] == *b"JFIF\0" {
                    let (x, y) = (
                        f64::from(u16_be(&app0[8..])),
                        f64::from(u16_be(&app0[10..])),
                    );
                    let scale = match app0[7] {
                        1 => Some(1.0),
                        2 => Some(2.54),
                        _ => None,
                    };
                    head.dpi = scale.filter(|_| x > 0.0 && y > 0.0).map(|s| (x * s, y * s));
                }
                skip(r, len - 12)?;
            }
            // SOF：除去 DHT（C4）、JPG（C8）、DAC（CC）
            0xC0..=0xCF if !matches!(code, 0xC4 | 0xC8 | 0xCC) && len >= 6 => {
                let sof = read_arr::<6>(r)?;
                head.bit_depth = Some(sof[0]);
                head.color = match sof[5] {
                    1 => Some("Gray"),
                    3 => Some("RGB"),
                    _ => None,
                };
                skip(r, len - 6)?;
            }
            _ => skip(r, len)?,
        }
    }
}

/// PNG：逐块走到 IDAT。IHDR 给颜色类型和位深，tRNS 表示有透明，acTL 表示 APNG。
/// 调用时已读过签名的前 4 个字节。
fn png_head(r: &mut Src<impl Read + Seek>, head: &mut Head) -> Option<()> {
    skip(r, 4)?;
    loop {
        let hdr = read_arr::<8>(r)?;
        let len = u64::from(u32_be(&hdr));
        match &hdr[4..] {
            b"IDAT" | b"IEND" => return Some(()),
            b"IHDR" if len >= 13 => {
                let ihdr = read_arr::<13>(r)?;
                head.bit_depth = Some(ihdr[8]);
                (head.color, head.has_alpha) = match ihdr[9] {
                    0 => (Some("Gray"), Some(false)),
                    2 => (Some("RGB"), Some(false)),
                    3 => (Some("Indexed"), Some(false)),
                    4 => (Some("GrayA"), Some(true)),
                    6 => (Some("RGBA"), Some(true)),
                    _ => (None, None),
                };
                skip(r, len - 13 + 4)?;
            }
            b"pHYs" if len >= 9 => {
                let phys = read_arr::<9>(r)?;
                if phys[8] == 1 {
                    head.dpi = ppm_to_dpi(u32_be(&phys), u32_be(&phys[4..]));
                }
                skip(r, len - 9 + 4)?;
            }
            b"tRNS" => {
                head.has_alpha = Some(true);
                skip(r, len + 4)?;
            }
            b"acTL" => {
                head.animated = true;
                skip(r, len + 4)?;
            }
            b"eXIf" if head.exif.is_none() => {
                head.exif = Some(read_vec(r, len)?);
                skip(r, 4)?;
            }
            _ => skip(r, len + 4)?,
        }
    }
}

/// WebP：RIFF 里逐块跳过。VP8X 给透明与动画标志，VP8L 头里有透明位。
fn webp_head(r: &mut Src<impl Read + Seek>, head: &mut Head) -> Option<()> {
    let riff = read_arr::<8>(r)?;
    if riff[4..] != *b"WEBP" {
        return None;
    }
    head.bit_depth = Some(8);
    let mut alpha = false;
    let result = (|| loop {
        let hdr = read_arr::<8>(r)?;
        let len = u64::from(u32_le(&hdr[4..]));
        let padded = len + (len & 1);
        match &hdr[..4] {
            b"VP8X" if len >= 10 => {
                let flags = read_arr::<1>(r)?[0];
                alpha |= flags & 0x10 != 0;
                head.animated = flags & 0x02 != 0;
                skip(r, padded - 1)?;
            }
            b"VP8L" if len >= 5 => {
                let l = read_arr::<5>(r)?;
                alpha |= l[0] == 0x2F && u32_le(&l[1..]) & (1 << 28) != 0;
                skip(r, padded - 5)?;
            }
            b"ALPH" => {
                alpha = true;
                skip(r, padded)?;
            }
            b"EXIF" if head.exif.is_none() => {
                let mut blob = read_vec(r, len)?;
                // 有的写入方误带了 JPEG 的 "Exif\0\0" 前缀
                if blob.starts_with(b"Exif\0\0") {
                    blob.drain(..6);
                }
                head.exif = Some(blob);
                skip(r, padded - len)?;
            }
            _ => skip(r, padded)?,
        }
    })();
    head.color = Some(if alpha { "RGBA" } else { "RGB" });
    head.has_alpha = Some(alpha);
    result
}

/// GIF：逻辑屏幕描述与全局颜色表。之后由 [`gif_frames`] 数帧。
fn gif_head(r: &mut Src<impl Read + Seek>, head: &mut Head) -> Option<()> {
    if read_arr::<2>(r)?[1] != b'a' {
        return None;
    }
    let lsd = read_arr::<7>(r)?;
    head.color = Some("Indexed");
    head.has_alpha = Some(false);
    let packed = lsd[4];
    if packed & 0x80 != 0 {
        let bits = (packed & 0x07) + 1;
        head.bit_depth = Some(bits);
        skip(r, 3 << bits)?;
    }
    head.gif = true;
    Some(())
}

/// 走 GIF 的块直到第二帧或结尾：两帧及以上为动图；途中的图形控制扩展带透明标志则有透明。
fn gif_frames(r: &mut Src<impl Read + Seek>, head: &mut Head) -> Option<()> {
    let mut frames = 0;
    loop {
        match read_arr::<1>(r)?[0] {
            0x21 => {
                if read_arr::<1>(r)?[0] == 0xF9 {
                    let gce = read_arr::<2>(r)?;
                    if gce[0] >= 1 && gce[1] & 0x01 != 0 {
                        head.has_alpha = Some(true);
                    }
                    skip(r, u64::from(gce[0]).saturating_sub(1))?;
                }
                skip_sub_blocks(r)?;
            }
            0x2C => {
                frames += 1;
                if frames >= 2 {
                    head.animated = true;
                    return Some(());
                }
                let desc = read_arr::<9>(r)?;
                if desc[8] & 0x80 != 0 {
                    skip(r, 3 << ((desc[8] & 0x07) + 1))?;
                }
                skip(r, 1)?;
                skip_sub_blocks(r)?;
            }
            _ => return Some(()),
        }
    }
}

fn skip_sub_blocks(r: &mut Src<impl Read + Seek>) -> Option<()> {
    loop {
        let len = read_arr::<1>(r)?[0];
        if len == 0 {
            return Some(());
        }
        skip(r, u64::from(len))?;
    }
}

/// BMP：信息头里的位数、像素密度；32 位且带非零 alpha 掩码才算有透明。
fn bmp_head(r: &mut Src<impl Read + Seek>, head: &mut Head) -> Option<()> {
    skip(r, 10)?;
    let size = u32_le(&read_arr::<4>(r)?);
    let (bpp, alpha) = if size == 12 {
        let core = read_arr::<8>(r)?;
        (u16::from_le_bytes([core[6], core[7]]), false)
    } else if size >= 40 {
        let info = read_arr::<36>(r)?;
        let bpp = u16::from_le_bytes([info[10], info[11]]);
        head.dpi = ppm_to_dpi(u32_le(&info[20..]), u32_le(&info[24..]));
        // V3 及以上的信息头在偏移 52（相对信息头起点）处有 alpha 掩码
        let alpha = size >= 56 && {
            skip(r, 52 - 40)?;
            u32_le(&read_arr::<4>(r)?) != 0
        };
        (bpp, alpha)
    } else {
        return None;
    };
    (head.color, head.bit_depth) = match bpp {
        1 | 2 | 4 | 8 => (Some("Indexed"), Some(bpp as u8)),
        16 => (Some("RGB"), None),
        24 => (Some("RGB"), Some(8)),
        32 if alpha => (Some("RGBA"), Some(8)),
        32 => (Some("RGB"), Some(8)),
        _ => (None, None),
    };
    head.has_alpha = head.color.map(|_| alpha);
    Some(())
}

/// 解析 TIFF 结构的 EXIF；某些项损坏时保留能读出的部分。
fn parse_exif(blob: &[u8]) -> Option<Exif> {
    let mut reader = exif::Reader::new();
    reader.continue_on_error(true);
    reader
        .read_raw(blob.to_vec())
        .or_else(|e| e.distill_partial_result(|_| {}))
        .ok()
}

fn field(exif: &Exif, tag: Tag) -> Option<&Value> {
    exif.get_field(tag, In::PRIMARY).map(|f| &f.value)
}

fn uint(exif: &Exif, tag: Tag) -> Option<u32> {
    field(exif, tag)?.get_uint(0)
}

fn rational(exif: &Exif, tag: Tag) -> Option<f64> {
    let v = match field(exif, tag)? {
        Value::Rational(v) => v.first()?.to_f64(),
        Value::SRational(v) => v.first()?.to_f64(),
        _ => return None,
    };
    v.is_finite().then_some(v)
}

fn ascii(exif: &Exif, tag: Tag) -> Option<String> {
    let Value::Ascii(parts) = field(exif, tag)? else {
        return None;
    };
    let s = String::from_utf8_lossy(parts.first()?);
    let s = s.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    (!s.is_empty()).then(|| s.to_owned())
}

/// 去掉多余的小数位：2.8 → "2.8"，50.0 → "50"。
fn decimal(v: f64) -> String {
    let s = format!("{v:.1}");
    s.strip_suffix(".0").map(str::to_owned).unwrap_or(s)
}

/// EXIF 分辨率（XResolution / YResolution 都在才算）。单位 3 为厘米，其余按英寸。
fn exif_dpi(exif: &Exif) -> Option<(f64, f64)> {
    let x = rational(exif, Tag::XResolution)?;
    let y = rational(exif, Tag::YResolution)?;
    let scale = if uint(exif, Tag::ResolutionUnit) == Some(3) {
        2.54
    } else {
        1.0
    };
    (x > 0.0 && y > 0.0).then_some((x * scale, y * scale))
}

fn exif_items(exif: &Exif) -> Vec<ExifItem> {
    EXIF_KEYS
        .iter()
        .filter_map(|&key| {
            let value = match key {
                "make" => ascii(exif, Tag::Make),
                "model" => ascii(exif, Tag::Model),
                "lens" => ascii(exif, Tag::LensModel),
                "dateTime" => {
                    ascii(exif, Tag::DateTimeOriginal).or_else(|| ascii(exif, Tag::DateTime))
                }
                "exposure" => rational(exif, Tag::ExposureTime)
                    .filter(|t| *t > 0.0)
                    .map(|t| {
                        // 1/t 四舍五入后不到 2（如 0.8 s）写成 "1/1 s" 不对，改用秒数
                        if t < 1.0 && (1.0 / t).round() >= 2.0 {
                            format!("1/{} s", (1.0 / t).round())
                        } else {
                            format!("{} s", decimal(t))
                        }
                    }),
                "fNumber" => rational(exif, Tag::FNumber).map(|f| format!("f/{}", decimal(f))),
                "iso" => uint(exif, Tag::PhotographicSensitivity).map(|n| n.to_string()),
                "focalLength" => {
                    rational(exif, Tag::FocalLength).map(|f| format!("{} mm", decimal(f)))
                }
                _ => None,
            }?;
            Some(ExifItem {
                key: key.to_owned(),
                value,
            })
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod testimg {
    //! 测试用的图片构造：手工拼 EXIF（TIFF 结构）并塞进 JPEG / PNG / WebP 容器。

    use glance_imaging::{RgbaView, encode_jpeg, encode_png_lossless, encode_webp};

    #[derive(Clone, Copy)]
    pub enum V {
        Ascii(&'static str),
        Short(u16),
        Long(u32),
        Rational(u32, u32),
    }

    pub const MAKE: u16 = 0x010F;
    pub const MODEL: u16 = 0x0110;
    pub const ORIENTATION: u16 = 0x0112;
    pub const EXIF_IFD: u16 = 0x8769;
    pub const ISO: u16 = 0x8827;

    /// 小端 TIFF：IFD0 放 ifd0 的项；exif 非空时另建 Exif IFD 并在 IFD0 里指向它。
    pub fn tiff(ifd0: &[(u16, V)], exif: &[(u16, V)]) -> Vec<u8> {
        let mut first: Vec<(u16, V)> = ifd0.to_vec();
        if !exif.is_empty() {
            first.push((EXIF_IFD, V::Long(0)));
        }
        first.sort_by_key(|(t, _)| *t);
        let mut out = b"II*\0\x08\0\0\0".to_vec();
        let probe = ifd(&first, 8);
        if !exif.is_empty() {
            let at = 8 + probe.len() as u32;
            for e in &mut first {
                if e.0 == EXIF_IFD {
                    e.1 = V::Long(at);
                }
            }
            out.extend(ifd(&first, 8));
            let mut sub = exif.to_vec();
            sub.sort_by_key(|(t, _)| *t);
            out.extend(ifd(&sub, at));
        } else {
            out.extend(probe);
        }
        out
    }

    /// 一个 IFD 及其外置数据；at 是它在 TIFF 里的绝对偏移。
    fn ifd(entries: &[(u16, V)], at: u32) -> Vec<u8> {
        let mut head = (entries.len() as u16).to_le_bytes().to_vec();
        let mut data: Vec<u8> = Vec::new();
        let data_at = at + 2 + 12 * entries.len() as u32 + 4;
        for (tag, v) in entries {
            head.extend(tag.to_le_bytes());
            let (typ, count, bytes): (u16, u32, Vec<u8>) = match v {
                V::Ascii(s) => {
                    let mut b = s.as_bytes().to_vec();
                    b.push(0);
                    (2, b.len() as u32, b)
                }
                V::Short(n) => (3, 1, n.to_le_bytes().to_vec()),
                V::Long(n) => (4, 1, n.to_le_bytes().to_vec()),
                V::Rational(n, d) => (5, 1, [n.to_le_bytes(), d.to_le_bytes()].concat()),
            };
            head.extend(typ.to_le_bytes());
            head.extend(count.to_le_bytes());
            if bytes.len() <= 4 {
                let mut inline = bytes;
                inline.resize(4, 0);
                head.extend(inline);
            } else {
                head.extend((data_at + data.len() as u32).to_le_bytes());
                data.extend(&bytes);
                if data.len() % 2 == 1 {
                    data.push(0);
                }
            }
        }
        head.extend(0u32.to_le_bytes());
        head.extend(data);
        head
    }

    fn opaque(w: u32, h: u32) -> Vec<u8> {
        (0..w * h)
            .flat_map(|i| [(i * 7) as u8, (i * 13) as u8, 90, 255])
            .collect()
    }

    pub fn jpeg(w: u32, h: u32) -> Vec<u8> {
        encode_jpeg(
            RgbaView {
                width: w,
                height: h,
                data: &opaque(w, h),
            },
            90,
            [0, 0, 0],
            None,
            None,
        )
        .unwrap()
    }

    /// 在 SOI 之后插入 EXIF 的 APP1 段。
    pub fn jpeg_with_exif(w: u32, h: u32, tiff: &[u8]) -> Vec<u8> {
        let plain = jpeg(w, h);
        let mut seg = vec![0xFF, 0xE1];
        seg.extend(((2 + 6 + tiff.len()) as u16).to_be_bytes());
        seg.extend(b"Exif\0\0");
        seg.extend(tiff);
        [&plain[..2], &seg[..], &plain[2..]].concat()
    }

    pub fn png(w: u32, h: u32) -> Vec<u8> {
        encode_png_lossless(
            RgbaView {
                width: w,
                height: h,
                data: &opaque(w, h),
            },
            None,
        )
        .unwrap()
    }

    /// 颜色和透明度足够多样，编码器不会把它降成调色板或去掉透明通道。
    pub fn rgba_png() -> Vec<u8> {
        let data: Vec<u8> = (0..32u32 * 32)
            .flat_map(|i| {
                [
                    (i % 251) as u8,
                    (i / 7) as u8,
                    (i * 3) as u8,
                    (i % 200) as u8 + 30,
                ]
            })
            .collect();
        encode_png_lossless(
            RgbaView {
                width: 32,
                height: 32,
                data: &data,
            },
            None,
        )
        .unwrap()
    }

    pub fn png_with_exif(w: u32, h: u32, tiff: &[u8]) -> Vec<u8> {
        png_with_chunk(w, h, b"eXIf", tiff)
    }

    /// 在 IHDR 之后插入一个块。
    pub fn png_with_chunk(w: u32, h: u32, kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let plain = png(w, h);
        let mut chunk = (data.len() as u32).to_be_bytes().to_vec();
        chunk.extend(kind);
        chunk.extend(data);
        chunk.extend(crc32(&chunk[4..]).to_be_bytes());
        let after_ihdr = 8 + 4 + 4 + 13 + 4;
        [&plain[..after_ihdr], &chunk[..], &plain[after_ihdr..]].concat()
    }

    /// PNG 块用的 CRC-32（多项式 0xEDB88320）。
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = !0u32;
        for &b in bytes {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    /// 扩展格式的 WebP：VP8X（带 EXIF 标志）+ 原有的 VP8 块 + EXIF 块。
    pub fn webp_with_exif(w: u32, h: u32, tiff: &[u8]) -> Vec<u8> {
        let plain = encode_webp(
            RgbaView {
                width: w,
                height: h,
                data: &opaque(w, h),
            },
            80,
            None,
            None,
        )
        .unwrap();
        assert_eq!(&plain[12..16], b"VP8 ");
        let mut chunks = b"VP8X".to_vec();
        chunks.extend(10u32.to_le_bytes());
        chunks.extend([0x08, 0, 0, 0]);
        chunks.extend(&(w - 1).to_le_bytes()[..3]);
        chunks.extend(&(h - 1).to_le_bytes()[..3]);
        chunks.extend(&plain[12..]);
        chunks.extend(b"EXIF");
        chunks.extend((tiff.len() as u32).to_le_bytes());
        chunks.extend(tiff);
        if tiff.len() % 2 == 1 {
            chunks.push(0);
        }
        let mut out = b"RIFF".to_vec();
        out.extend((4 + chunks.len() as u32).to_le_bytes());
        out.extend(b"WEBP");
        out.extend(chunks);
        out
    }

    /// 1×1、24 位、每米 3780 像素的 BMP。
    pub fn bmp() -> Vec<u8> {
        let mut bmp = b"BM".to_vec();
        bmp.extend(58u32.to_le_bytes());
        bmp.extend([0u8; 4]);
        bmp.extend(54u32.to_le_bytes());
        bmp.extend(40u32.to_le_bytes());
        bmp.extend(1i32.to_le_bytes());
        bmp.extend(1i32.to_le_bytes());
        bmp.extend(1u16.to_le_bytes());
        bmp.extend(24u16.to_le_bytes());
        bmp.extend([0u8; 8]);
        bmp.extend(3780u32.to_le_bytes());
        bmp.extend(3780u32.to_le_bytes());
        bmp.extend([0u8; 8]);
        bmp.extend([10, 20, 30, 0]);
        bmp
    }

    /// 1×1 的 GIF，frames 帧。
    pub fn gif(frames: usize) -> Vec<u8> {
        let mut out = b"GIF89a\x01\x00\x01\x00\x80\x00\x00".to_vec();
        out.extend([0, 0, 0, 255, 255, 255]);
        for _ in 0..frames {
            out.extend([0x21, 0xF9, 4, 0, 10, 0, 0, 0]);
            out.extend([0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0]);
            out.extend([2, 2, 0x44, 0x01, 0]);
        }
        out.push(0x3B);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::testimg::*;
    use super::*;
    use std::fs;

    fn write(dir: &Path, name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let p = dir.join(name);
        fs::write(&p, bytes).unwrap();
        p
    }

    #[test]
    fn display_size_swaps_for_orientations_5_to_8() {
        let tmp = tempfile::tempdir().unwrap();
        for (o, want) in [
            (1, (40, 20)),
            (3, (40, 20)),
            (5, (20, 40)),
            (6, (20, 40)),
            (7, (20, 40)),
            (8, (20, 40)),
        ] {
            let t = tiff(&[(ORIENTATION, V::Short(o))], &[]);
            let p = write(
                tmp.path(),
                &format!("o{o}.jpg"),
                &jpeg_with_exif(40, 20, &t),
            );
            assert_eq!(display_size(&p), Some(want), "方向 {o}");
        }
        let plain = write(tmp.path(), "plain.jpg", &jpeg(40, 20));
        assert_eq!(display_size(&plain), Some((40, 20)));
    }

    #[test]
    fn display_size_follows_orientation_in_png_and_webp_like_thumbnails() {
        let tmp = tempfile::tempdir().unwrap();
        let t = tiff(&[(ORIENTATION, V::Short(6))], &[]);
        let p = write(tmp.path(), "o6.png", &png_with_exif(40, 20, &t));
        assert_eq!(display_size(&p), Some((20, 40)));
        let w = write(tmp.path(), "o6.webp", &webp_with_exif(40, 20, &t));
        assert_eq!(display_size(&w), Some((20, 40)));
        // 与缩略图管线实际转正的结果一致
        let j = write(tmp.path(), "o6.jpg", &jpeg_with_exif(40, 20, &t));
        for f in [&p, &w, &j] {
            let thumb = glance_imaging::make_thumbnail(&fs::read(f).unwrap(), 1000).unwrap();
            assert_eq!(display_size(f), Some((thumb.width, thumb.height)), "{f:?}");
        }
    }

    #[test]
    fn display_size_of_png_is_header_size() {
        let tmp = tempfile::tempdir().unwrap();
        let p = write(tmp.path(), "a.png", &png(4, 2));
        assert_eq!(display_size(&p), Some((4, 2)));
    }

    #[test]
    fn display_size_of_garbage_is_none() {
        let tmp = tempfile::tempdir().unwrap();
        let p = write(tmp.path(), "bad.jpg", b"not an image at all");
        assert_eq!(display_size(&p), None);
        assert_eq!(display_size(&tmp.path().join("missing.png")), None);
    }

    #[test]
    fn details_reports_alpha_and_color() {
        let tmp = tempfile::tempdir().unwrap();
        let p = write(tmp.path(), "a.png", &rgba_png());
        let d = image_details(&p).unwrap();
        assert_eq!(d.color.as_deref(), Some("RGBA"));
        assert_eq!(d.has_alpha, Some(true));
        assert_eq!(d.bit_depth, Some(8));
        assert!(!d.animated);
        assert_eq!(d.path, p.to_string_lossy());
        assert_eq!(
            Some(d.mtime_ms),
            crate::catalog::scan::stamp_of(&p).map(|s| s.mtime_ms)
        );

        let j = write(tmp.path(), "a.jpg", &jpeg(8, 8));
        let d = image_details(&j).unwrap();
        assert_eq!(d.color.as_deref(), Some("RGB"));
        assert_eq!(d.has_alpha, Some(false));
        assert_eq!(d.bit_depth, Some(8));
    }

    #[test]
    fn exif_blob_is_tiff_for_every_container() {
        let t = tiff(&[(MAKE, V::Ascii("Acme"))], &[]);
        let cases = [
            ("a.jpg", jpeg_with_exif(16, 16, &t)),
            ("a.png", png_with_exif(16, 16, &t)),
            ("a.webp", webp_with_exif(16, 16, &t)),
        ];
        for (name, bytes) in cases {
            assert_eq!(exif_blob(&bytes).as_deref(), Some(t.as_slice()), "{name}");
        }
        assert_eq!(exif_blob(&jpeg(16, 16)), None);
        assert_eq!(exif_blob(b""), None);
    }

    #[test]
    fn details_lists_exif_in_fixed_order() {
        let tmp = tempfile::tempdir().unwrap();
        let t = tiff(
            &[(MODEL, V::Ascii("EOS R5")), (MAKE, V::Ascii("Canon"))],
            &[(ISO, V::Short(400))],
        );
        let p = write(tmp.path(), "e.jpg", &jpeg_with_exif(8, 8, &t));
        let d = image_details(&p).unwrap();
        let item = |k: &str, v: &str| ExifItem {
            key: k.into(),
            value: v.into(),
        };
        assert_eq!(
            d.exif,
            vec![
                item("make", "Canon"),
                item("model", "EOS R5"),
                item("iso", "400")
            ]
        );
    }

    #[test]
    fn details_formats_exposure_aperture_and_focal_length() {
        let tmp = tempfile::tempdir().unwrap();
        let t = tiff(
            &[],
            &[
                (0x829A, V::Rational(1, 250)),
                (0x829D, V::Rational(28, 10)),
                (0x920A, V::Rational(50, 1)),
            ],
        );
        let p = write(tmp.path(), "e.jpg", &jpeg_with_exif(8, 8, &t));
        let d = image_details(&p).unwrap();
        let item = |k: &str, v: &str| ExifItem {
            key: k.into(),
            value: v.into(),
        };
        assert_eq!(
            d.exif,
            vec![
                item("exposure", "1/250 s"),
                item("fNumber", "f/2.8"),
                item("focalLength", "50 mm")
            ]
        );
    }

    #[test]
    fn exposure_near_one_second_is_written_in_seconds() {
        let tmp = tempfile::tempdir().unwrap();
        for (i, (num, den, want)) in [
            (1, 1, "1 s"),
            (4, 5, "0.8 s"),
            (3, 5, "1/2 s"),
            (1, 250, "1/250 s"),
        ]
        .into_iter()
        .enumerate()
        {
            let t = tiff(&[], &[(0x829A, V::Rational(num, den))]);
            let p = write(tmp.path(), &format!("x{i}.jpg"), &jpeg_with_exif(8, 8, &t));
            let d = image_details(&p).unwrap();
            assert_eq!(d.exif.len(), 1);
            assert_eq!(d.exif[0].value, want);
        }
    }

    #[test]
    fn details_reads_dpi_from_exif_resolution() {
        let tmp = tempfile::tempdir().unwrap();
        let t = tiff(
            &[
                (0x011A, V::Rational(300, 1)),
                (0x011B, V::Rational(300, 1)),
                (0x0128, V::Short(2)),
            ],
            &[],
        );
        let p = write(tmp.path(), "e.webp", &webp_with_exif(8, 8, &t));
        assert_eq!(image_details(&p).unwrap().dpi, Some((300.0, 300.0)));
        let plain = write(tmp.path(), "plain.png", &png(2, 2));
        assert_eq!(image_details(&plain).unwrap().dpi, None);
    }

    #[test]
    fn details_reads_dpi_from_png_phys() {
        let tmp = tempfile::tempdir().unwrap();
        // 每米 5000 / 10000 像素，单位为米
        let phys = [5000u32.to_be_bytes(), 10000u32.to_be_bytes()].concat();
        let p = write(
            tmp.path(),
            "p.png",
            &png_with_chunk(2, 2, b"pHYs", &[&phys[..], &[1]].concat()),
        );
        assert_eq!(image_details(&p).unwrap().dpi, Some((127.0, 254.0)));
    }

    const WEBUI: &[u8] =
        b"parameters\0a cat, masterpiece\nNegative prompt: blurry\nSteps: 20, Sampler: Euler";

    #[test]
    fn details_reads_ai_info() {
        let tmp = tempfile::tempdir().unwrap();
        let p = write(tmp.path(), "ai.png", &png_with_chunk(2, 2, b"tEXt", WEBUI));
        let d = image_details_with_ai(&p).unwrap();
        let ai = d.ai.as_ref().expect("ai");
        assert_eq!(ai.tool, glance_imaging::AiTool::WebUi);
        assert_eq!(ai.prompt, "a cat, masterpiece");
        let plain = write(tmp.path(), "plain.png", &png(2, 2));
        let d = image_details_with_ai(&plain).unwrap();
        assert!(d.ai.is_none());
        assert!(serde_json::to_value(&d).unwrap().get("ai").is_none());
        let v = serde_json::to_value(image_details_with_ai(&p).unwrap()).unwrap();
        assert_eq!(v["ai"]["tool"], "webui");
    }

    #[test]
    fn shared_image_details_never_reads_ai() {
        let tmp = tempfile::tempdir().unwrap();
        let p = write(tmp.path(), "ai.png", &png_with_chunk(2, 2, b"tEXt", WEBUI));
        assert!(image_details(&p).unwrap().ai.is_none());
    }

    /// 在 IDAT 之后、IEND 之前插入一个块，并把 IDAT 之前垫上大块 `pad` 字节的无关块。
    fn png_text_after_idat(pad: usize, data: &[u8]) -> Vec<u8> {
        let base = png(2, 2);
        let iend = base.len() - 12;
        let chunk = |kind: &[u8; 4], d: &[u8]| {
            let mut c = (d.len() as u32).to_be_bytes().to_vec();
            c.extend(kind);
            c.extend(d);
            c.extend(crc32(&c[4..]).to_be_bytes());
            c
        };
        let after_ihdr = 8 + 4 + 4 + 13 + 4;
        [
            &base[..after_ihdr],
            &chunk(b"zzZz", &vec![7u8; pad])[..],
            &base[after_ihdr..iend],
            &chunk(b"tEXt", data)[..],
            &base[iend..],
        ]
        .concat()
    }

    #[test]
    fn details_finds_png_text_after_idat_in_a_large_file() {
        let tmp = tempfile::tempdir().unwrap();
        // 文件比任何文件头读取都大，文本块在 IDAT 之后
        let bytes = png_text_after_idat(8 << 20, WEBUI);
        assert!(bytes.len() > 8 << 20);
        let p = write(tmp.path(), "big.png", &bytes);
        let ai = image_details_with_ai(&p).unwrap().ai.expect("ai");
        assert_eq!(ai.prompt, "a cat, masterpiece");
        assert!(image_details(&p).unwrap().ai.is_none());
    }

    #[test]
    fn png_text_walk_skips_oversized_or_truncated_chunks() {
        let mut cur = io::Cursor::new(png_text_after_idat(0, WEBUI)[..60].to_vec());
        assert!(png_text_stream(&mut cur).is_none());
        let mut cur = io::Cursor::new(b"not a png at all".to_vec());
        assert!(png_text_stream(&mut cur).is_none());
    }

    #[test]
    fn details_reads_ai_info_from_jpeg_and_webp_user_comment() {
        let tmp = tempfile::tempdir().unwrap();
        let mut uc = b"ASCII\0\0\0".to_vec();
        uc.extend(b"a dog, best quality\nNegative prompt: ugly\nSteps: 30, Sampler: DPM++");
        let mut t = b"II*\0".to_vec();
        t.extend(8u32.to_le_bytes());
        t.extend(1u16.to_le_bytes());
        t.extend(0x8769u16.to_le_bytes());
        t.extend(4u16.to_le_bytes());
        t.extend(1u32.to_le_bytes());
        t.extend(26u32.to_le_bytes());
        t.extend(0u32.to_le_bytes());
        t.extend(1u16.to_le_bytes());
        t.extend(0x9286u16.to_le_bytes());
        t.extend(7u16.to_le_bytes());
        t.extend((uc.len() as u32).to_le_bytes());
        t.extend(44u32.to_le_bytes());
        t.extend(0u32.to_le_bytes());
        t.extend(&uc);
        for (name, bytes) in [
            ("a.jpg", jpeg_with_exif(8, 8, &t)),
            ("a.webp", webp_with_exif(8, 8, &t)),
        ] {
            let p = write(tmp.path(), name, &bytes);
            let ai = image_details_with_ai(&p).unwrap().ai;
            assert_eq!(ai.expect(name).prompt, "a dog, best quality", "{name}");
            assert!(image_details(&p).unwrap().ai.is_none());
        }
    }

    #[test]
    fn details_reads_bmp_info_header() {
        let tmp = tempfile::tempdir().unwrap();
        // 1×1、24 位、每米 3780 像素
        let p = write(tmp.path(), "a.bmp", &bmp());
        let d = image_details(&p).unwrap();
        assert_eq!(
            (d.color.as_deref(), d.bit_depth, d.has_alpha),
            (Some("RGB"), Some(8), Some(false))
        );
        let (x, y) = d.dpi.unwrap();
        assert!((x - 96.012).abs() < 1e-9 && (y - 96.012).abs() < 1e-9);
        assert_eq!(display_size(&p), Some((1, 1)));
    }

    #[test]
    fn details_of_missing_file_is_none() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(image_details(&tmp.path().join("gone.png")).is_none());
    }

    #[test]
    fn details_flags_animated_gif() {
        let tmp = tempfile::tempdir().unwrap();
        let two = write(tmp.path(), "two.gif", &gif(2));
        let d = image_details(&two).unwrap();
        assert!(d.animated);
        assert_eq!(d.color.as_deref(), Some("Indexed"));
        let one = write(tmp.path(), "one.gif", &gif(1));
        assert!(!image_details(&one).unwrap().animated);
    }

    #[test]
    fn basket_entry_reads_name_dir_size_dims() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("cards")).unwrap();
        let bytes = png(30, 20);
        let p = write(&tmp.path().join("cards"), "a.png", &bytes);
        let registry = crate::catalog::registry::Registry::default();
        let id = registry.register(&p);
        let e = basket_entry(&registry, id).unwrap();
        assert_eq!(e.id, id.0);
        assert_eq!(e.name, "a.png");
        assert_eq!(e.dir_name, "cards");
        assert_eq!(e.size, bytes.len() as u64);
        assert_eq!((e.w, e.h), (Some(30), Some(20)));
        assert_eq!(e.mtime_ms, stamp_of(&p).unwrap().mtime_ms as f64);
    }

    #[test]
    fn basket_entry_meta_skips_dims() {
        let tmp = tempfile::tempdir().unwrap();
        let p = write(tmp.path(), "a.png", &png(30, 20));
        let registry = crate::catalog::registry::Registry::default();
        let id = registry.register(&p);
        let e = basket_entry_meta(&registry, id).unwrap();
        assert_eq!(e.name, "a.png");
        assert_eq!((e.w, e.h), (None, None));
    }

    #[test]
    fn basket_entry_none_when_deleted_or_unknown() {
        let tmp = tempfile::tempdir().unwrap();
        let p = write(tmp.path(), "a.png", &png(2, 2));
        let registry = crate::catalog::registry::Registry::default();
        let id = registry.register(&p);
        assert!(basket_entry(&registry, id).is_some());
        fs::remove_file(&p).unwrap();
        assert!(basket_entry(&registry, id).is_none());
        assert!(basket_entry(&registry, crate::catalog::registry::FileId(999_999)).is_none());
    }

    #[test]
    fn details_by_id_resolves_through_the_registry() {
        let tmp = tempfile::tempdir().unwrap();
        let p = write(tmp.path(), "a.png", &png(2, 2));
        let registry = crate::catalog::registry::Registry::default();
        let id = registry.register(&p);
        assert_eq!(
            details_by_id(&registry, id).unwrap().path,
            p.to_string_lossy()
        );
        assert!(details_by_id(&registry, crate::catalog::registry::FileId(999)).is_err());
    }

    /// 各格式的样张（JPEG / PNG / WebP 带 EXIF，GIF 两帧，BMP）。
    fn robustness_samples() -> Vec<(&'static str, Vec<u8>)> {
        let t = tiff(
            &[
                (MAKE, V::Ascii("Canon")),
                (ORIENTATION, V::Short(6)),
                (0x011A, V::Rational(300, 1)),
            ],
            &[(ISO, V::Short(400)), (0x829A, V::Rational(1, 250))],
        );
        vec![
            ("jpg", jpeg_with_exif(8, 8, &t)),
            ("png", png_with_exif(8, 8, &t)),
            ("webp", webp_with_exif(8, 8, &t)),
            ("gif", gif(2)),
            ("bmp", bmp()),
        ]
    }

    #[test]
    fn truncated_files_never_panic() {
        let tmp = tempfile::tempdir().unwrap();
        for (ext, bytes) in robustness_samples() {
            let p = tmp.path().join(format!("t.{ext}"));
            for cut in 0..=bytes.len() {
                fs::write(&p, &bytes[..cut]).unwrap();
                let _ = display_size(&p);
                let _ = image_details(&p);
            }
        }
    }

    #[test]
    fn oversized_length_fields_never_panic() {
        // 依次把每个位置起的 4 个字节改成 0xFF（盖住各处的长度、偏移、计数字段），再改成 0x7F
        let tmp = tempfile::tempdir().unwrap();
        for (ext, bytes) in robustness_samples() {
            let p = tmp.path().join(format!("o.{ext}"));
            for fill in [0xFFu8, 0x7F] {
                for at in 0..bytes.len() {
                    let mut b = bytes.clone();
                    let end = (at + 4).min(b.len());
                    b[at..end].fill(fill);
                    fs::write(&p, &b).unwrap();
                    let _ = display_size(&p);
                    let _ = image_details(&p);
                }
            }
        }
    }

    #[test]
    fn image_status_cases() {
        use crate::decode::{CodecState, Decoder, Gate, no_codec_decoder};
        use glance_syscodec::{CodecError, Image, Kind};
        fn ok(_: &[u8], _: Kind, _: u64, _: Option<u32>) -> Result<Image, CodecError> {
            Ok(Image {
                width: 1,
                height: 1,
                rgba: vec![0, 0, 0, 255],
                icc: None,
            })
        }
        fn bad(_: &[u8], _: Kind, _: u64, _: Option<u32>) -> Result<Image, CodecError> {
            Err(CodecError::Decode("坏".into()))
        }
        fn fresh(sys: crate::decode::SysDecode) -> Decoder {
            Decoder {
                sys,
                codecs: Box::leak(Box::new(CodecState::new())),
                gate: Box::leak(Box::new(Gate::new(2))),
            }
        }
        let tmp = tempfile::tempdir().unwrap();
        let heic = write(
            tmp.path(),
            "a.heic",
            &glance_imaging::heif::testkit::sample(&Default::default()),
        );
        // (a) 已知缺失：不再试解（换成能解的替身也仍是 noCodec）。
        let d = no_codec_decoder();
        let _ = d.thumbnail(&fs::read(&heic).unwrap(), 64);
        assert_eq!(d.codecs.missing(Kind::Heif), Some(true));
        let d = Decoder { sys: ok, ..d };
        assert_eq!(image_status(&heic, &d), Ok(ImageStatus::NoCodec));
        // (b) 状态未知、试解报 NoCodec：noCodec，状态记为缺失。
        let d = no_codec_decoder();
        assert_eq!(image_status(&heic, &d), Ok(ImageStatus::NoCodec));
        assert_eq!(d.codecs.missing(Kind::Heif), Some(true));
        // (c) 解码出错：broken。
        assert_eq!(image_status(&heic, &fresh(bad)), Ok(ImageStatus::Broken));
        // 试解成功：ok（之前的失败是一时的）。
        assert_eq!(image_status(&heic, &fresh(ok)), Ok(ImageStatus::Ok));
        // (d) 垃圾字节、不是 HEIF 的文件：broken，不调系统解码器。
        let junk = write(tmp.path(), "junk.heic", b"not an image at all");
        assert_eq!(
            image_status(&junk, &no_codec_decoder()),
            Ok(ImageStatus::Broken)
        );
        // 好的 PNG：试解成功即 ok（不再只认 HEIF）。
        let png = write(tmp.path(), "b.png", &png(4, 4));
        assert_eq!(image_status(&png, &no_codec_decoder()), Ok(ImageStatus::Ok));
        // (e) 文件不在：Err。
        assert!(image_status(&tmp.path().join("gone.heic"), &no_codec_decoder()).is_err());
        assert_eq!(
            serde_json::to_value(ImageStatus::NoCodec).unwrap(),
            "noCodec"
        );
        assert_eq!(serde_json::to_value(ImageStatus::Ok).unwrap(), "ok");
        assert_eq!(serde_json::to_value(ImageStatus::Broken).unwrap(), "broken");
        assert_eq!(
            serde_json::to_value(ImageStatus::NoPreview).unwrap(),
            "noPreview"
        );
    }

    #[test]
    fn image_status_by_id_rejects_unknown_id() {
        let reg = Registry::default();
        assert!(image_status_by_id(&reg, FileId(99), &crate::decode::no_codec_decoder()).is_err());
    }

    fn heif_file(
        dir: &Path,
        name: &str,
        o: &glance_imaging::heif::testkit::SampleOpts,
    ) -> std::path::PathBuf {
        write(dir, name, &glance_imaging::heif::testkit::sample(o))
    }

    #[test]
    fn heif_head_fills_details() {
        use glance_imaging::heif::testkit::{ExifSpec, SampleOpts};
        let tmp = tempfile::tempdir().unwrap();
        let t = tiff(&[(MAKE, V::Ascii("Apple"))], &[]);
        let o = SampleOpts {
            major: *b"avis",
            pixi: Some(vec![10, 10, 10]),
            aux_urn: Some("urn:mpeg:mpegB:cicp:systems:auxiliary:alpha"),
            exif: Some(ExifSpec {
                iloc_version: 1,
                skip: 6,
                tiff: t,
            }),
            ..Default::default()
        };
        let p = heif_file(tmp.path(), "a.avif", &o);
        let d = image_details(&p).unwrap();
        assert_eq!(d.bit_depth, Some(10));
        assert_eq!(d.has_alpha, Some(true));
        assert_eq!(d.color.as_deref(), Some("RGBA"));
        assert!(d.animated);
        assert_eq!(d.exif[0].key, "make");
        assert_eq!(d.exif[0].value, "Apple");
        let bytes = std::fs::read(&p).unwrap();
        assert_eq!(
            exif_blob(&bytes).map(|b| b.starts_with(b"II*\0")),
            Some(true)
        );

        let p = heif_file(tmp.path(), "b.heic", &SampleOpts::default());
        let d = image_details(&p).unwrap();
        assert_eq!(d.color.as_deref(), Some("RGB"));
        assert_eq!(d.has_alpha, Some(false));
        assert!(!d.animated);
        assert!(d.exif.is_empty());
    }

    #[test]
    fn png_without_exif_has_no_gps() {
        let tmp = tempfile::tempdir().unwrap();
        let p = write(tmp.path(), "a.png", &png(4, 2));
        assert_eq!(image_details(&p).unwrap().gps, None);
    }

    #[test]
    fn heif_exif_gps_shows_in_details() {
        use glance_imaging::heif::testkit::{ExifSpec, SampleOpts};
        use glance_imaging::testkit::{GPS_SAMPLES, gps_exif};
        let tmp = tempfile::tempdir().unwrap();
        let o = SampleOpts {
            exif: Some(ExifSpec {
                iloc_version: 1,
                skip: 6,
                tiff: gps_exif(&GPS_SAMPLES[0].1),
            }),
            ..Default::default()
        };
        let p = heif_file(tmp.path(), "g.heic", &o);
        let g = image_details(&p).unwrap().gps.unwrap();
        assert_eq!(g.coords, "31.23042° N, 121.47370° E");
    }

    #[test]
    fn display_size_uses_irot_not_exif() {
        use glance_imaging::heif::testkit::{ExifSpec, SampleOpts};
        let tmp = tempfile::tempdir().unwrap();
        let t = tiff(&[(ORIENTATION, V::Short(6))], &[]);
        let exif = Some(ExifSpec {
            iloc_version: 0,
            skip: 0,
            tiff: t,
        });
        let o = SampleOpts {
            size: (40, 20),
            irot: Some(0),
            exif: exif.clone(),
            ..Default::default()
        };
        let p = heif_file(tmp.path(), "o.heic", &o);
        assert_eq!(display_size(&p), Some((40, 20)));
        let o = SampleOpts {
            size: (40, 20),
            irot: Some(1),
            exif,
            ..Default::default()
        };
        let p = heif_file(tmp.path(), "r.heic", &o);
        assert_eq!(display_size(&p), Some((20, 40)));
    }

    fn psd_spec(mode: glance_imaging::psd::PsdMode, depth: u16, merged: bool) -> Vec<u8> {
        use glance_imaging::psd::PsdMode;
        use glance_imaging::testkit::{PsdSpec, psd};
        let (w, h) = (5u32, 4u32);
        let channels: u16 = match mode {
            PsdMode::Rgb => 3,
            _ => 1,
        };
        let bytes_per = u32::from(depth / 8);
        psd(PsdSpec {
            w,
            h,
            mode,
            depth,
            channels,
            rle: false,
            merged,
            transparent: false,
            icc: None,
            layer_bytes: 256,
            pixels: vec![9; (u32::from(channels) * w * h * bytes_per) as usize],
        })
    }

    const SVG_DECL: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20"/></svg>"#;
    const SVG_VIEWBOX: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 30.5 15"><rect width="30" height="15"/></svg>"#;

    #[test]
    fn display_size_matches_decode() {
        use glance_imaging::psd::PsdMode;
        use glance_imaging::testkit::{tga, tiff_rgb16};
        let tmp = tempfile::tempdir().unwrap();
        let cases: Vec<(&str, Vec<u8>, (u32, u32))> = vec![
            ("o1.tif", tiff_rgb16(6, 5, Some(1)), (6, 5)),
            ("o6.tif", tiff_rgb16(6, 5, Some(6)), (5, 6)),
            ("o8.tif", tiff_rgb16(6, 5, Some(8)), (5, 6)),
            ("plain.tif", tiff_rgb16(6, 5, None), (6, 5)),
            ("td.tga", tga(3, 2, 2, 24, 0, true, &[7; 18]), (3, 2)),
            ("bu.tga", tga(3, 2, 2, 24, 0, false, &[7; 18]), (3, 2)),
            ("td_rle.tga", tga(3, 2, 10, 32, 8, true, &[7; 24]), (3, 2)),
            ("bu_rle.tga", tga(3, 2, 10, 24, 0, false, &[7; 18]), (3, 2)),
            ("a.psd", psd_spec(PsdMode::Rgb, 8, true), (5, 4)),
            ("decl.svg", SVG_DECL.to_vec(), (40, 20)),
            ("vb.svg", SVG_VIEWBOX.to_vec(), (31, 15)),
        ];
        for (name, bytes, want) in cases {
            let p = write(tmp.path(), name, &bytes);
            let read = crate::catalog::source::read_image(&p).unwrap().bytes;
            let d = glance_imaging::decode_rgba(&read, u64::MAX).unwrap();
            assert_eq!((d.width, d.height), want, "{name} 解码");
            assert_eq!(display_size(&p), Some(want), "{name}");
        }
    }

    #[test]
    fn details_new_formats() {
        use glance_imaging::psd::PsdMode;
        use glance_imaging::testkit::{tga, tiff_cmyk8, tiff_multipage, tiff_rgb16};
        let tmp = tempfile::tempdir().unwrap();
        let get =
            |name: &str, bytes: &[u8]| image_details(&write(tmp.path(), name, bytes)).unwrap();

        let d = get("c.tif", &tiff_cmyk8(3, 2));
        assert_eq!((d.color.as_deref(), d.bit_depth), (Some("CMYK"), Some(8)));
        assert!(!d.vector && !d.multi_page);
        let d = get("r.tif", &tiff_rgb16(3, 2, None));
        assert_eq!((d.color.as_deref(), d.bit_depth), (Some("RGB"), Some(16)));
        assert_eq!(d.has_alpha, Some(false));
        assert!(get("m.tif", &tiff_multipage(2, 2, 2)).multi_page);

        let d = get("a.tga", &tga(2, 2, 2, 32, 8, false, &[7; 16]));
        assert_eq!(
            (d.color.as_deref(), d.has_alpha),
            (Some("RGBA"), Some(true))
        );
        assert_eq!(d.bit_depth, Some(8));

        let d = get("g.psd", &psd_spec(PsdMode::Gray, 16, true));
        assert_eq!((d.color.as_deref(), d.bit_depth), (Some("Gray"), Some(16)));
        assert_eq!(d.has_alpha, Some(false));
        let d = get("c.psd", &psd_spec(PsdMode::Duotone, 8, true));
        assert_eq!(d.color.as_deref(), Some("Duotone"));

        let d = get("a.svg", SVG_DECL);
        assert!(d.vector);
        assert_eq!((d.color.as_deref(), d.bit_depth, d.dpi), (None, None, None));
        assert!(!d.multi_page);
        let json = serde_json::to_value(&d).unwrap();
        assert_eq!(json["vector"], true);
        assert_eq!(json["multiPage"], false);
    }

    #[test]
    fn display_size_of_psd_reads_only_the_header() {
        use glance_imaging::psd::PsdMode;
        // 资源段声明 16 MB、文件在段长字段之后就结束：目录扫描只看文件头，照样给出宽高
        let full = psd_spec(PsdMode::Rgb, 8, true);
        let color_len = u32::from_be_bytes(full[26..30].try_into().unwrap()) as usize;
        let res_at = 30 + color_len;
        let mut b = full[..res_at + 4].to_vec();
        b[res_at..res_at + 4].copy_from_slice(&(16u32 << 20).to_be_bytes());
        let tmp = tempfile::tempdir().unwrap();
        let p = write(tmp.path(), "big-res.psd", &b);
        assert_eq!(display_size(&p), Some((5, 4)));
    }

    #[test]
    fn multi_page_reexported_for_callers() {
        use glance_imaging::testkit::tiff_multipage;
        let mp = |b: Vec<u8>| tiff_multi_page(&mut std::io::Cursor::new(b));
        assert_eq!(mp(tiff_multipage(2, 2, 2)), Some(true));
        assert_eq!(mp(tiff_multipage(2, 2, 1)), Some(false));
    }

    #[test]
    fn image_status_all_formats() {
        use crate::decode::no_codec_decoder;
        use glance_imaging::psd::PsdMode;
        use glance_imaging::testkit::{tga, tiff_rgb16};
        let tmp = tempfile::tempdir().unwrap();
        let st = |name: &str, bytes: &[u8]| {
            image_status(&write(tmp.path(), name, bytes), &no_codec_decoder()).unwrap()
        };
        assert_eq!(
            st("n.psd", &psd_spec(PsdMode::Rgb, 8, false)),
            ImageStatus::NoPreview
        );
        assert_eq!(
            st("y.psd", &psd_spec(PsdMode::Rgb, 8, true)),
            ImageStatus::Ok
        );
        let good_tga = tga(4, 4, 2, 24, 0, false, &[7; 48]);
        assert_eq!(st("t.tga", &good_tga), ImageStatus::Ok);
        assert_eq!(st("cut.tga", &good_tga[..30]), ImageStatus::Broken);
        assert_eq!(st("a.tif", &tiff_rgb16(4, 4, None)), ImageStatus::Ok);
        assert_eq!(st("a.svg", SVG_DECL), ImageStatus::Ok);
        let heic = glance_imaging::heif::testkit::sample(&Default::default());
        assert_eq!(st("a.heic", &heic), ImageStatus::NoCodec);
    }

    #[test]
    fn new_formats_truncated_never_panic() {
        use glance_imaging::psd::PsdMode;
        use glance_imaging::testkit::{tga, tiff_multipage};
        let tmp = tempfile::tempdir().unwrap();
        let samples: Vec<(&str, Vec<u8>)> = vec![
            ("tif", tiff_multipage(2, 2, 2)),
            ("tga", tga(2, 2, 10, 32, 8, true, &[7; 16])),
            ("psd", psd_spec(PsdMode::Rgb, 8, true)),
            ("svg", SVG_DECL.to_vec()),
        ];
        for (ext, bytes) in samples {
            let p = tmp.path().join(format!("t.{ext}"));
            for cut in 0..=bytes.len() {
                fs::write(&p, &bytes[..cut]).unwrap();
                let _ = display_size(&p);
                let _ = image_details(&p);
            }
        }
    }

    /// 新格式的头部解析若 panic（第三方解析库），显示尺寸返回 None、详情照常给出（各项为空），
    /// 不把 panic 展开到目录会话线程。
    #[test]
    fn head_parser_panic_yields_none() {
        let tmp = tempfile::tempdir().unwrap();
        let svg = write(tmp.path(), "a.svg", SVG_DECL);
        let psd = write(
            tmp.path(),
            "a.psd",
            &psd_spec(glance_imaging::psd::PsdMode::Rgb, 8, true),
        );
        let tif = write(
            tmp.path(),
            "a.tif",
            &glance_imaging::testkit::tiff_rgb16(4, 4, None),
        );
        let tga = write(
            tmp.path(),
            "a.tga",
            &glance_imaging::testkit::tga(4, 4, 2, 24, 0, false, &[7; 48]),
        );
        let _armed = super::ForcePanic::arm();
        for p in [&svg, &psd, &tif, &tga] {
            assert_eq!(display_size(p), None, "{p:?}");
            let d = image_details(p).expect("详情照常给出");
            assert_eq!(
                (d.color, d.bit_depth, d.vector),
                (None, None, false),
                "{p:?}"
            );
        }
    }

    #[test]
    fn wall_ms_validates_and_counts_from_epoch() {
        assert_eq!(wall_ms(1970, 1, 1, 0, 0, 0, 0), Some(0));
        assert_eq!(wall_ms(2026, 11, 3, 14, 5, 9, 250), Some(1_793_714_709_250));
        assert_eq!(wall_ms(2024, 2, 29, 0, 0, 0, 0), Some(1_709_164_800_000)); // 闰年
        for bad in [
            (0, 0, 0, 0, 0, 0),
            (2026, 13, 1, 0, 0, 0),
            (2026, 2, 30, 0, 0, 0),
            (2025, 2, 29, 0, 0, 0),
            (2026, 1, 1, 24, 0, 0),
            (2026, 1, 1, 0, 60, 0),
            (2026, 1, 1, 0, 0, 60),
            (1969, 12, 31, 0, 0, 0),
            (10000, 1, 1, 0, 0, 0),
        ] {
            assert_eq!(
                wall_ms(bad.0, bad.1, bad.2, bad.3, bad.4, bad.5, 0),
                None,
                "{bad:?}"
            );
        }
    }

    const DATE_TIME: u16 = 0x0132;
    const DATE_TIME_ORIGINAL: u16 = 0x9003;
    const SUBSEC_ORIGINAL: u16 = 0x9291;

    /// 带时间标签的 EXIF（TIFF 结构）。
    fn exif_with_times(
        original: Option<&'static str>,
        modified: Option<&'static str>,
        subsec: Option<&'static str>,
    ) -> Vec<u8> {
        let mut ifd0 = vec![];
        if let Some(m) = modified {
            ifd0.push((DATE_TIME, V::Ascii(m)));
        }
        let mut sub = vec![];
        if let Some(o) = original {
            sub.push((DATE_TIME_ORIGINAL, V::Ascii(o)));
        }
        if let Some(s) = subsec {
            sub.push((SUBSEC_ORIGINAL, V::Ascii(s)));
        }
        tiff(&ifd0, &sub)
    }

    fn shot_of(
        original: Option<&'static str>,
        modified: Option<&'static str>,
        subsec: Option<&'static str>,
    ) -> Option<i64> {
        let blob = exif_with_times(original, modified, subsec);
        shot_ms(&parse_exif(&blob).unwrap())
    }

    #[test]
    fn shot_ms_prefers_original_then_datetime() {
        let a = "2026:11:03 14:05:09";
        assert_eq!(shot_of(Some(a), None, None), Some(1_793_714_709_000));
        assert_eq!(shot_of(None, Some(a), None), Some(1_793_714_709_000));
        assert_eq!(
            shot_of(Some("0000:00:00 00:00:00"), Some(a), None),
            Some(1_793_714_709_000)
        );
        assert_eq!(
            shot_of(Some("2025:01:01 00:00:00"), Some(a), None),
            Some(1_735_689_600_000)
        );
        assert_eq!(
            shot_of(Some("0000:00:00 00:00:00"), Some("garbage"), None),
            None
        );
        assert_eq!(shot_of(None, None, None), None);
    }

    #[test]
    fn shot_ms_takes_three_subsec_digits_only_with_original() {
        let a = "2026:11:03 14:05:09";
        assert_eq!(shot_of(Some(a), None, Some("25")), Some(1_793_714_709_250));
        assert_eq!(
            shot_of(Some(a), None, Some("123456")),
            Some(1_793_714_709_123)
        );
        assert_eq!(shot_of(Some(a), None, Some("ab")), Some(1_793_714_709_000));
        assert_eq!(shot_of(None, Some(a), Some("25")), Some(1_793_714_709_000));
    }

    #[test]
    fn shot_ms_rejects_malformed_strings() {
        for bad in [
            "2026:11:03",
            "                   ",
            "2026-11-03 14:05:09",
            "2026:11:03 14:05:9",
        ] {
            assert_eq!(shot_of(Some(bad), None, None), None, "{bad:?}");
        }
    }

    #[test]
    fn file_meta_reads_time_from_jpeg_png_webp_heif() {
        use glance_imaging::heif::testkit::{ExifSpec, SampleOpts};
        let tmp = tempfile::tempdir().unwrap();
        let t = exif_with_times(Some("2026:11:03 14:05:09"), None, None);
        let heif = SampleOpts {
            size: (40, 20),
            exif: Some(ExifSpec {
                iloc_version: 1,
                skip: 6,
                tiff: t.clone(),
            }),
            ..Default::default()
        };
        let files = [
            write(tmp.path(), "a.jpg", &jpeg_with_exif(40, 20, &t)),
            write(tmp.path(), "a.png", &png_with_exif(40, 20, &t)),
            write(tmp.path(), "a.webp", &webp_with_exif(40, 20, &t)),
            heif_file(tmp.path(), "a.heic", &heif),
        ];
        for p in &files {
            let m = file_meta(p);
            assert_eq!(m.shot_ms, Some(1_793_714_709_000), "{p:?}");
            assert_eq!(m.dims, Some((40, 20)), "{p:?}");
            assert_eq!(m.dims, display_size(p), "{p:?}");
        }
    }

    fn no_exif_samples(dir: &Path) -> Vec<std::path::PathBuf> {
        use glance_imaging::psd::PsdMode;
        vec![
            write(dir, "a.gif", &gif(1)),
            write(dir, "a.bmp", &bmp()),
            write(
                dir,
                "a.tif",
                &glance_imaging::testkit::tiff_rgb16(4, 4, None),
            ),
            write(dir, "a.psd", &psd_spec(PsdMode::Rgb, 8, true)),
            write(
                dir,
                "a.tga",
                &glance_imaging::testkit::tga(4, 4, 2, 24, 0, false, &[7; 48]),
            ),
            write(dir, "a.svg", SVG_DECL),
        ]
    }

    #[test]
    fn file_meta_has_no_time_for_formats_without_exif_path() {
        let tmp = tempfile::tempdir().unwrap();
        for p in no_exif_samples(tmp.path()) {
            let m = file_meta(&p);
            assert_eq!(m.shot_ms, None, "{p:?}");
            assert!(m.dims.is_some(), "{p:?}");
            assert_eq!(m.dims, display_size(&p), "{p:?}");
        }
    }

    #[test]
    fn file_meta_survives_panic() {
        let tmp = tempfile::tempdir().unwrap();
        let p = write(
            tmp.path(),
            "a.tif",
            &glance_imaging::testkit::tiff_rgb16(4, 4, None),
        );
        let _g = ForcePanic::arm();
        assert_eq!(file_meta(&p), FileMeta::default());
    }

    #[test]
    fn file_meta_ignores_oversized_exif() {
        use glance_imaging::heif::testkit::{ExifSpec, SampleOpts};
        let tmp = tempfile::tempdir().unwrap();
        let mut t = exif_with_times(Some("2026:11:03 14:05:09"), None, None);
        t.resize(MAX_EXIF as usize + 16, 0);
        let o = SampleOpts {
            size: (40, 20),
            exif: Some(ExifSpec {
                iloc_version: 1,
                skip: 6,
                tiff: t,
            }),
            ..Default::default()
        };
        let p = heif_file(tmp.path(), "big.heic", &o);
        let m = file_meta(&p);
        assert_eq!(m.shot_ms, None);
        assert_eq!(m.dims, Some((40, 20)));
    }
}
