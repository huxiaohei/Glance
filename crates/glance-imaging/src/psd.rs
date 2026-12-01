//! PSD：精简读取（跳过图层，只留合成图）与合成图解码。
//!
//! 文件结构（全部大端）：26 字节文件头、色彩模式数据段、图像资源段、图层与蒙版段、合成图数据。
//! 所有长度一律不信：先与文件长度比较，越界就是损坏；不按文件里写的长度预先分配超过实际剩余字节的内存。

use std::io::{Cursor, Read, Seek, SeekFrom};

use crate::error::ImagingError;
use crate::thumb::{Decoded, DecodedWithIcc};

/// 色彩模式数据段保留的上限：调色板图必须正好 768 字节；其他模式超过就跳过不读
/// （只有调色板图用得到这段数据）。
const MAX_COLOR_MODE_DATA: u64 = 768;
/// 图层段里附加信息块最多走多少个。
const MAX_EXTRA_BLOCKS: usize = 64;
/// 图像资源段的上限：超过就整段跳过（拿不到 ICC 与版本信息）。
const MAX_RESOURCES: u64 = 16 * 1024 * 1024;
/// PSD 宽高的上限（PSB 才更大，这里不认 PSB）。
const MAX_DIM: u32 = 30000;
/// 合成图的像素数上限（512 MiB 的 RGBA8，与 `image` 默认的分配预算一致）。PSD 是自己解的，
/// 不走 `image` 的预算：调用方给的 `max_pixels` 再大，[`decode`] 也按这个上限截住。
pub const PSD_MAX_PIXELS: u64 = 134_217_728;
const RES_ICC: u16 = 0x040F;
const RES_VERSION: u16 = 0x0421;

/// PSD 色彩模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PsdMode {
    Bitmap,
    Gray,
    Indexed,
    Rgb,
    Cmyk,
    Multichannel,
    Duotone,
    Lab,
}

impl PsdMode {
    fn from_code(c: u16) -> Option<Self> {
        Some(match c {
            0 => Self::Bitmap,
            1 => Self::Gray,
            2 => Self::Indexed,
            3 => Self::Rgb,
            4 => Self::Cmyk,
            7 => Self::Multichannel,
            8 => Self::Duotone,
            9 => Self::Lab,
            _ => return None,
        })
    }

    /// 详情里显示的名字。
    pub fn label(self) -> &'static str {
        match self {
            Self::Bitmap => "Bitmap",
            Self::Gray => "Gray",
            Self::Indexed => "Indexed",
            Self::Rgb => "RGB",
            Self::Cmyk => "CMYK",
            Self::Multichannel => "Multichannel",
            Self::Duotone => "Duotone",
            Self::Lab => "Lab",
        }
    }

    /// 颜色通道数；其后的第一个附加通道在图层数为负时是整体透明度。
    fn color_channels(self, channels: u16) -> u16 {
        match self {
            Self::Bitmap | Self::Gray | Self::Indexed | Self::Duotone => 1,
            Self::Rgb | Self::Lab => 3,
            Self::Cmyk => 4,
            Self::Multichannel => channels,
        }
    }
}

/// 只读文件头与前几段得到的信息（不读合成图）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PsdInfo {
    pub width: u32,
    pub height: u32,
    pub channels: u16,
    pub depth: u16,
    pub mode: PsdMode,
    /// 版本信息资源（0x0421）的 `hasRealMergedData`；没有该资源或资源段被跳过时按真。
    pub has_merged: bool,
    /// 合成图是否带透明度；图层段开头读不到时为 None。
    pub has_alpha: Option<bool>,
}

#[derive(Debug, Clone, Copy)]
struct Header {
    channels: u16,
    height: u32,
    width: u32,
    depth: u16,
    mode: PsdMode,
}

impl Header {
    /// 一行一个通道的字节数。
    fn row_len(&self) -> u64 {
        (u64::from(self.width) * u64::from(self.depth)).div_ceil(8)
    }

    /// 透明度通道的下标：图层数为负且颜色通道之后还有通道时才有。
    fn alpha_channel(&self, transparent: bool) -> Option<u16> {
        let base = self.mode.color_channels(self.channels);
        (transparent && self.channels > base).then_some(base)
    }
}

fn bad(msg: &str) -> ImagingError {
    ImagingError::Decode(format!("PSD {msg}"))
}

fn io_err(e: std::io::Error) -> ImagingError {
    ImagingError::Decode(format!("PSD 读取失败：{e}"))
}

/// 文件里来的长度转 usize；转不了（32 位平台上过大）就当损坏。
fn to_usize(v: u64) -> Result<usize, ImagingError> {
    usize::try_from(v).map_err(|_| bad("长度超出范围"))
}

fn be16(b: &[u8]) -> u16 {
    u16::from_be_bytes([b[0], b[1]])
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

/// 按自己记的位置读源；越过 `file_len` 的读取一律当作损坏。
struct Src<'a, R> {
    r: &'a mut R,
    pos: u64,
    len: u64,
}

impl<R: Read + Seek> Src<'_, R> {
    fn remaining(&self) -> u64 {
        self.len.saturating_sub(self.pos)
    }

    fn read_vec(&mut self, n: u64) -> Result<Vec<u8>, ImagingError> {
        if n > self.remaining() {
            return Err(bad("数据被截断"));
        }
        let mut v = vec![0u8; to_usize(n)?];
        self.r.read_exact(&mut v).map_err(io_err)?;
        self.pos += n;
        Ok(v)
    }

    fn read_u32(&mut self) -> Result<u32, ImagingError> {
        Ok(be32(&self.read_vec(4)?))
    }

    fn skip(&mut self, n: u64) -> Result<(), ImagingError> {
        if n > self.remaining() {
            return Err(bad("段长超出文件"));
        }
        self.pos += n;
        self.r.seek(SeekFrom::Start(self.pos)).map_err(io_err)?;
        Ok(())
    }
}

/// 合成图之前的各段：文件头、色彩模式数据、保留下来的两个资源、图层数的正负。
struct Prefix {
    head: [u8; 26],
    header: Header,
    color_data: Vec<u8>,
    icc: Option<Vec<u8>>,
    /// 版本信息资源的原始数据（保留进精简文件）。
    version: Option<Vec<u8>>,
    has_merged: bool,
}

fn read_header<R: Read + Seek>(s: &mut Src<R>) -> Result<([u8; 26], Header), ImagingError> {
    let v = s.read_vec(26)?;
    let mut head = [0u8; 26];
    head.copy_from_slice(&v);
    if &head[..4] != b"8BPS" {
        return Err(bad("签名不对"));
    }
    if be16(&head[4..]) != 1 {
        return Err(bad("版本不是 1（PSB 不支持）"));
    }
    let channels = be16(&head[12..]);
    let height = be32(&head[14..]);
    let width = be32(&head[18..]);
    let depth = be16(&head[22..]);
    let mode = PsdMode::from_code(be16(&head[24..])).ok_or_else(|| bad("色彩模式未知"))?;
    if !(1..=56).contains(&channels)
        || !(1..=MAX_DIM).contains(&width)
        || !(1..=MAX_DIM).contains(&height)
        || !matches!(depth, 1 | 8 | 16 | 32)
    {
        return Err(bad("文件头无效"));
    }
    Ok((
        head,
        Header {
            channels,
            height,
            width,
            depth,
            mode,
        },
    ))
}

/// 从资源段里取出 ICC 与版本信息。块结构有问题时停在那里，已取到的照样用
/// （合成图的位置由段长决定，不受影响）。
fn pick_resources(res: &[u8]) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
    let (mut icc, mut version) = (None, None);
    let mut p = 0usize;
    while res.len().saturating_sub(p) >= 12 && &res[p..p + 4] == b"8BIM" {
        let id = be16(&res[p + 4..]);
        let name_len = usize::from(res[p + 6]);
        // Pascal 名字（长度字节 + 名字）补齐到偶数
        let name_total = (1 + name_len).next_multiple_of(2);
        let size_at = p + 6 + name_total;
        let Some(size) = res.get(size_at..size_at + 4).map(be32) else {
            break;
        };
        let data_at = size_at + 4;
        let Ok(size) = usize::try_from(size) else {
            break;
        };
        let Some(data_end) = data_at.checked_add(size) else {
            break;
        };
        let Some(data) = res.get(data_at..data_end) else {
            break;
        };
        match id {
            RES_ICC => icc = Some(data.to_vec()),
            RES_VERSION => version = Some(data.to_vec()),
            _ => {}
        }
        p = data_end + (size & 1);
    }
    (icc, version)
}

fn read_prefix<R: Read + Seek>(s: &mut Src<R>) -> Result<Prefix, ImagingError> {
    let (head, header) = read_header(s)?;
    let cmd_len = u64::from(s.read_u32()?);
    let color_data = if header.mode == PsdMode::Indexed {
        if cmd_len != MAX_COLOR_MODE_DATA {
            return Err(bad("调色板长度不是 768 字节"));
        }
        s.read_vec(cmd_len)?
    } else if cmd_len > MAX_COLOR_MODE_DATA {
        s.skip(cmd_len)?;
        Vec::new()
    } else {
        s.read_vec(cmd_len)?
    };
    let res_len = u64::from(s.read_u32()?);
    if res_len > s.remaining() {
        return Err(bad("资源段超出文件"));
    }
    let (icc, version) = if res_len > MAX_RESOURCES {
        s.skip(res_len)?;
        (None, None)
    } else {
        pick_resources(&s.read_vec(res_len)?)
    };
    // 版本信息：u32 版本号，其后 1 字节 hasRealMergedData
    let has_merged = version
        .as_ref()
        .and_then(|v| v.get(4))
        .is_none_or(|&b| b != 0);
    Ok(Prefix {
        head,
        header,
        color_data,
        icc,
        version,
        has_merged,
    })
}

/// 图层与蒙版段：读开头 10 字节（段长、图层信息长度、图层数）取图层数的正负，然后按段长跳过整段。
/// 图层信息长度为 0 时（16 / 32 位文档），图层信息放在附加信息块 `Lr16` / `Lr32` 里：
/// 跳过全局蒙版，逐个读块头（签名 + 键 + 长度，12 字节）找它，最多 64 个块、不越出段尾；
/// 块结构有问题就停下按不透明处理，不报错。返回合成图是否带透明度（图层数为负）。
fn read_layer_head<R: Read + Seek>(s: &mut Src<R>) -> Result<bool, ImagingError> {
    let lm_len = u64::from(s.read_u32()?);
    if lm_len > s.remaining() {
        return Err(bad("图层段超出文件"));
    }
    let end = s.pos + lm_len;
    let transparent = layer_count_negative(s, end).unwrap_or(false);
    s.skip(end - s.pos)?;
    Ok(transparent)
}

/// 在 `[s.pos, end)` 内找图层数；找不到或结构不对返回 None。
fn layer_count_negative<R: Read + Seek>(s: &mut Src<R>, end: u64) -> Option<bool> {
    let left = |s: &Src<R>| end - s.pos;
    if left(s) < 4 {
        return None;
    }
    let info_len = s.read_u32().ok()?;
    if info_len > 0 {
        if info_len < 2 || left(s) < 2 {
            return None;
        }
        return Some((be16(&s.read_vec(2).ok()?) as i16) < 0);
    }
    // 全局图层蒙版信息
    if left(s) < 4 {
        return None;
    }
    let mask_len = u64::from(s.read_u32().ok()?);
    if mask_len > left(s) {
        return None;
    }
    s.skip(mask_len).ok()?;
    for _ in 0..MAX_EXTRA_BLOCKS {
        if left(s) < 12 {
            return None;
        }
        let h = s.read_vec(12).ok()?;
        if &h[..4] != b"8BIM" && &h[..4] != b"8B64" {
            return None;
        }
        let len = u64::from(be32(&h[8..]));
        if len > left(s) {
            return None;
        }
        if &h[4..8] == b"Lr16" || &h[4..8] == b"Lr32" {
            if len < 2 {
                return None;
            }
            return Some((be16(&s.read_vec(2).ok()?) as i16) < 0);
        }
        s.skip(len).ok()?;
    }
    None
}

/// 合成图数据的布局：压缩方式、RLE 的行长表、数据（不含压缩方式字段与行长表）的总长。
struct Layout {
    rle: bool,
    rows: Vec<u16>,
    data_len: u64,
}

/// 读压缩方式与行长表并核对长度；读源停在合成图数据开头。
fn read_layout<R: Read + Seek>(s: &mut Src<R>, h: &Header) -> Result<Layout, ImagingError> {
    let comp = be16(&s.read_vec(2)?);
    let row_len = h.row_len();
    let nrows = u64::from(h.height) * u64::from(h.channels);
    match comp {
        0 => {
            let data_len = row_len * nrows;
            if data_len > s.remaining() {
                return Err(bad("合成图数据被截断"));
            }
            Ok(Layout {
                rle: false,
                rows: Vec::new(),
                data_len,
            })
        }
        1 => {
            // 每行至少一个重复包（2 字节出 128 字节），至多每字节 2 字节（字面包 1 字节）。
            let min_row = row_len.div_ceil(128) * 2;
            let max_row = row_len * 2;
            if nrows * 2 + nrows * min_row > s.remaining() {
                return Err(bad("合成图数据被截断"));
            }
            let table = s.read_vec(nrows * 2)?;
            let rows: Vec<u16> = table.chunks_exact(2).map(be16).collect();
            let mut data_len = 0u64;
            for &n in &rows {
                let n = u64::from(n);
                if n < min_row || n > max_row {
                    return Err(bad("RLE 行长无效"));
                }
                data_len += n;
            }
            if data_len > s.remaining() {
                return Err(bad("合成图数据被截断"));
            }
            Ok(Layout {
                rle: true,
                rows,
                data_len,
            })
        }
        _ => Err(bad("不支持的压缩方式")),
    }
}

/// 精简读取：原文件头 + 色彩模式数据 + 只含 ICC 与版本信息的资源段 + 10 字节的图层段（保留图层数的正负）
/// + 合成图数据。图层数据一律跳过不读。读源由调用方打开，`file_len` 是文件的实际长度。
pub fn slim<R: Read + Seek>(r: &mut R, file_len: u64) -> Result<Vec<u8>, ImagingError> {
    r.seek(SeekFrom::Start(0)).map_err(io_err)?;
    let mut s = Src {
        r,
        pos: 0,
        len: file_len,
    };
    let p = read_prefix(&mut s)?;
    let transparent = read_layer_head(&mut s)?;
    let layout = read_layout(&mut s, &p.header)?;
    let data = s.read_vec(layout.data_len)?;

    let mut res = Vec::new();
    for (id, d) in [(RES_ICC, &p.icc), (RES_VERSION, &p.version)] {
        if let Some(d) = d {
            res.extend_from_slice(b"8BIM");
            res.extend_from_slice(&id.to_be_bytes());
            res.extend_from_slice(&[0, 0]);
            res.extend_from_slice(&(d.len() as u32).to_be_bytes());
            res.extend_from_slice(d);
            if d.len() % 2 == 1 {
                res.push(0);
            }
        }
    }
    let mut out = Vec::with_capacity(
        64 + p.color_data.len() + res.len() + layout.rows.len() * 2 + data.len(),
    );
    out.extend_from_slice(&p.head);
    out.extend_from_slice(&(p.color_data.len() as u32).to_be_bytes());
    out.extend_from_slice(&p.color_data);
    out.extend_from_slice(&(res.len() as u32).to_be_bytes());
    out.extend_from_slice(&res);
    out.extend_from_slice(&6u32.to_be_bytes());
    out.extend_from_slice(&2u32.to_be_bytes());
    out.extend_from_slice(&(if transparent { -1i16 } else { 0 }).to_be_bytes());
    out.extend_from_slice(&u16::from(layout.rle).to_be_bytes());
    for n in &layout.rows {
        out.extend_from_slice(&n.to_be_bytes());
    }
    out.extend_from_slice(&data);
    Ok(out)
}

/// 签名 `8BPS` 且版本为 1 才是 PSD；版本 2 是 PSB，按读不出处理。
pub fn is_psd(bytes: &[u8]) -> bool {
    bytes.starts_with(b"8BPS") && bytes.get(4..6) == Some(&[0, 1])
}

/// 只看文件头的宽高（目录扫描用，不读资源段）：签名 `8BPS`、版本 1，宽高须在 1..=30000，
/// 与解码时的文件头检查一致。`header` 至少 22 字节，否则 None。
pub fn dims(header: &[u8]) -> Option<(u32, u32)> {
    let h = header.get(..22)?;
    if &h[..4] != b"8BPS" || be16(&h[4..]) != 1 {
        return None;
    }
    let (height, width) = (be32(&h[14..]), be32(&h[18..]));
    ((1..=MAX_DIM).contains(&width) && (1..=MAX_DIM).contains(&height)).then_some((width, height))
}

/// 只读文件头、色彩模式数据、资源段与图层段开头 10 字节，不读合成图。
/// 文件头或资源段读不出时返回 None；图层段读不出时 `has_alpha` 为 None。
pub fn probe<R: Read + Seek>(r: &mut R, file_len: u64) -> Option<PsdInfo> {
    r.seek(SeekFrom::Start(0)).ok()?;
    let mut s = Src {
        r,
        pos: 0,
        len: file_len,
    };
    let p = read_prefix(&mut s).ok()?;
    let h = p.header;
    let has_alpha = read_layer_head(&mut s)
        .ok()
        .map(|t| h.alpha_channel(t).is_some());
    Some(PsdInfo {
        width: h.width,
        height: h.height,
        channels: h.channels,
        depth: h.depth,
        mode: h.mode,
        has_merged: p.has_merged,
        has_alpha,
    })
}

/// 解出合成图（RGBA8）。输入是 `slim` 的输出或完整文件。
/// 支持 RGB、灰度、双色调（按灰度）、CMYK（朴素公式，不做色彩管理）、调色板（只 8 位）；
/// 位深 8、16、32（浮点夹到 0..1）。位图、Lab、多通道返回 Unsupported；
/// 版本信息说没有合成图时返回 NoPreview；宽 × 高超过 max_pixels 或 [`PSD_MAX_PIXELS`] 返回 TooLarge
/// （在分配像素缓冲之前）。
/// ICC 原样带出（是否只留 RGB 由调用方决定）。
pub fn decode(bytes: &[u8], max_pixels: u64) -> Result<DecodedWithIcc, ImagingError> {
    let mut cur = Cursor::new(bytes);
    let mut s = Src {
        r: &mut cur,
        pos: 0,
        len: bytes.len() as u64,
    };
    let p = read_prefix(&mut s)?;
    let h = p.header;
    let kind = match (h.mode, h.depth) {
        (PsdMode::Rgb, 8 | 16 | 32) => Kind::Rgb,
        (PsdMode::Gray | PsdMode::Duotone, 8 | 16 | 32) => Kind::Gray,
        (PsdMode::Cmyk, 8 | 16 | 32) => Kind::Cmyk,
        (PsdMode::Indexed, 8) => Kind::Indexed,
        (
            PsdMode::Rgb
            | PsdMode::Gray
            | PsdMode::Duotone
            | PsdMode::Cmyk
            | PsdMode::Indexed
            | PsdMode::Bitmap
            | PsdMode::Multichannel
            | PsdMode::Lab,
            _,
        ) => return Err(ImagingError::Unsupported),
    };
    let base = h.mode.color_channels(h.channels);
    if h.channels < base {
        return Err(bad("通道数不足"));
    }
    if !p.has_merged {
        return Err(ImagingError::NoPreview);
    }
    if u64::from(h.width) * u64::from(h.height) > max_pixels.min(PSD_MAX_PIXELS) {
        return Err(ImagingError::TooLarge);
    }
    let (w, ht) = (to_usize(h.width.into())?, to_usize(h.height.into())?);
    let transparent = read_layer_head(&mut s)?;
    let layout = read_layout(&mut s, &h)?;
    let data_at = to_usize(s.pos)?;
    let data = &bytes[data_at..data_at + to_usize(layout.data_len)?];
    let alpha = h.alpha_channel(transparent);
    let row_len = to_usize(h.row_len())?;

    // 各通道逐行解出、转 8 位后直接写进 RGBA 缓冲，不留整张的通道平面。
    let size = w
        .checked_mul(ht)
        .and_then(|n| n.checked_mul(4))
        .ok_or(ImagingError::TooLarge)?;
    let mut rgba = vec![255u8; size];
    let mut row = vec![0u8; row_len];
    let mut row8 = vec![0u8; w];
    let mut at = 0usize;
    let mut chan = 0u16;
    let wanted = |c: u16| c < base || Some(c) == alpha;
    let last = alpha.unwrap_or(base - 1);
    while chan <= last {
        for y in 0..ht {
            let n = if layout.rle {
                usize::from(layout.rows[usize::from(chan) * ht + y])
            } else {
                row_len
            };
            if wanted(chan) {
                let src = &data[at..at + n];
                let src = if layout.rle {
                    unpack_bits(src, &mut row)?;
                    &row[..]
                } else {
                    src
                };
                to_u8(src, h.depth, &mut row8);
                let line = &mut rgba[y * w * 4..(y + 1) * w * 4];
                if chan >= base {
                    for (px, &v) in line.chunks_exact_mut(4).zip(&row8) {
                        px[3] = v;
                    }
                } else if kind == Kind::Cmyk && chan == 3 {
                    // PSD 里 CMYK 存的是反向值：存 255 即无墨。R = (255-C)(255-K)/255 = 存C × 存K / 255。
                    for (px, &k) in line.chunks_exact_mut(4).zip(&row8) {
                        for c in &mut px[..3] {
                            *c = ((u32::from(*c) * u32::from(k) + 127) / 255) as u8;
                        }
                    }
                } else {
                    let slot = usize::from(chan);
                    for (px, &v) in line.chunks_exact_mut(4).zip(&row8) {
                        px[slot] = v;
                    }
                }
            }
            at += n;
        }
        chan += 1;
    }

    for px in rgba.chunks_exact_mut(4) {
        match kind {
            Kind::Rgb | Kind::Cmyk => {}
            Kind::Gray => {
                px[1] = px[0];
                px[2] = px[0];
            }
            Kind::Indexed => {
                let k = usize::from(px[0]);
                px[0] = p.color_data[k];
                px[1] = p.color_data[256 + k];
                px[2] = p.color_data[512 + k];
            }
        }
        if alpha.is_some() {
            unmatte(px);
        }
    }
    Ok(DecodedWithIcc {
        decoded: Decoded {
            width: h.width,
            height: h.height,
            rgba,
        },
        icc: p.icc,
    })
}

/// 解码支持的颜色种类（由模式与位深决定，不支持的在入口就返回 Unsupported）。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Rgb,
    /// 灰度与双色调
    Gray,
    Cmyk,
    Indexed,
}

/// 带透明的合成图颜色是与白底混合过的：还原成未混合的颜色。a = 0 时颜色记 0。
fn unmatte(px: &mut [u8]) {
    let a = u32::from(px[3]);
    match a {
        0 => px[..3].fill(0),
        255 => {}
        _ => {
            for c in &mut px[..3] {
                let v = u32::from(*c).saturating_sub(255 - a);
                *c = ((v * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
}

/// PackBits 解一行：n 在 0..=127 复制 n+1 字节，-127..=-1 重复下一字节 1-n 次，-128 跳过。
/// 输出必须恰好填满 `out`，多了少了都是损坏。每轮至少消耗 1 字节输入。
fn unpack_bits(src: &[u8], out: &mut [u8]) -> Result<(), ImagingError> {
    let overrun = || bad("RLE 行解出的字节数不对");
    let (mut i, mut o) = (0usize, 0usize);
    while i < src.len() {
        let n = src[i] as i8;
        i += 1;
        if n >= 0 {
            let k = n as usize + 1;
            let lit = src.get(i..i + k).ok_or_else(|| bad("RLE 数据被截断"))?;
            out.get_mut(o..o + k)
                .ok_or_else(overrun)?
                .copy_from_slice(lit);
            i += k;
            o += k;
        } else if n != -128 {
            let k = (1 - i16::from(n)) as usize;
            let v = *src.get(i).ok_or_else(|| bad("RLE 数据被截断"))?;
            out.get_mut(o..o + k).ok_or_else(overrun)?.fill(v);
            i += 1;
            o += k;
        }
    }
    if o != out.len() {
        return Err(overrun());
    }
    Ok(())
}

/// 一行样本转 8 位：16 位按比例四舍五入，32 位浮点夹到 0..1（NaN 当 0）。
fn to_u8(src: &[u8], depth: u16, out: &mut [u8]) {
    match depth {
        16 => {
            for (o, s) in out.iter_mut().zip(src.chunks_exact(2)) {
                *o = ((u32::from(be16(s)) * 255 + 32767) / 65535) as u8;
            }
        }
        32 => {
            for (o, s) in out.iter_mut().zip(src.chunks_exact(4)) {
                let v = f32::from_be_bytes([s[0], s[1], s[2], s[3]]);
                let v = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
                *o = (v * 255.0).round() as u8;
            }
        }
        _ => out.copy_from_slice(&src[..out.len()]),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn dims_reads_header_only() {
        let mut h = b"8BPS\0\x01\0\0\0\0\0\0\0\x03".to_vec();
        h.extend(200u32.to_be_bytes());
        h.extend(300u32.to_be_bytes());
        assert_eq!(super::dims(&h), Some((300, 200)));
        assert_eq!(super::dims(&h[..21]), None);
        let mut psb = h.clone();
        psb[5] = 2;
        assert_eq!(super::dims(&psb), None);
        let mut sig = h.clone();
        sig[0] = b'X';
        assert_eq!(super::dims(&sig), None);
        for (hh, ww) in [(0u32, 300u32), (200, 0), (30001, 300), (200, 30001)] {
            let mut b = h.clone();
            b[14..18].copy_from_slice(&hh.to_be_bytes());
            b[18..22].copy_from_slice(&ww.to_be_bytes());
            assert_eq!(super::dims(&b), None, "{hh}x{ww}");
        }
        let mut max = h.clone();
        max[14..18].copy_from_slice(&30000u32.to_be_bytes());
        assert_eq!(super::dims(&max), Some((300, 30000)));
    }

    use super::*;
    use crate::testkit::{self, PsdSpec};
    use std::io::{Cursor, Read, Seek, SeekFrom};
    use std::time::{Duration, Instant};

    fn spec(w: u32, h: u32, mode: PsdMode, depth: u16, channels: u16, pixels: Vec<u8>) -> PsdSpec {
        PsdSpec {
            w,
            h,
            mode,
            depth,
            channels,
            rle: false,
            merged: true,
            transparent: false,
            icc: None,
            layer_bytes: 0,
            pixels,
        }
    }

    fn dec(bytes: &[u8]) -> Result<DecodedWithIcc, ImagingError> {
        decode(bytes, u64::MAX)
    }

    fn px(d: &DecodedWithIcc, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * d.decoded.width + x) * 4) as usize;
        d.decoded.rgba[i..i + 4].try_into().unwrap()
    }

    fn slim_of(bytes: &[u8]) -> Result<Vec<u8>, ImagingError> {
        slim(&mut Cursor::new(bytes), bytes.len() as u64)
    }

    /// 4×2 RGB 8 位：平面顺序，带一段重复值以便 RLE 出重复包。
    fn rgb8_planes() -> (Vec<u8>, Vec<[u8; 3]>) {
        let px: Vec<[u8; 3]> = (0..8u8)
            .map(|i| {
                if i < 4 {
                    [200, 100, 50]
                } else {
                    [i, i * 10, 255 - i]
                }
            })
            .collect();
        let mut planes = Vec::new();
        for c in 0..3 {
            planes.extend(px.iter().map(|p| p[c]));
        }
        (planes, px)
    }

    /// 文件头声明 12000 × 12000（1.44 亿像素）、数据只有几十字节的 PSD：缩略图与显示（不设上限的解码）
    /// 都在分配像素缓冲之前报 TooLarge。
    #[test]
    fn psd_over_budget_is_too_large_before_allocating() {
        let mut s = spec(2, 2, PsdMode::Rgb, 8, 3, vec![7; 12]);
        s.rle = true;
        let mut b = testkit::psd(s);
        b[14..18].copy_from_slice(&12000u32.to_be_bytes());
        b[18..22].copy_from_slice(&12000u32.to_be_bytes());
        const { assert!(12000u64 * 12000 > PSD_MAX_PIXELS) };
        let t = Instant::now();
        assert!(matches!(
            crate::make_thumbnail(&b, 320),
            Err(ImagingError::TooLarge)
        ));
        assert!(matches!(
            crate::decode_rgba_icc(&b, u64::MAX),
            Err(ImagingError::TooLarge)
        ));
        assert!(matches!(dec(&b), Err(ImagingError::TooLarge)));
        assert!(t.elapsed() < Duration::from_secs(1));
        assert_eq!(PSD_MAX_PIXELS, 134_217_728);
    }

    #[test]
    fn rgb8_raw_and_rle() {
        let (planes, expect) = rgb8_planes();
        for rle in [false, true] {
            let mut s = spec(4, 2, PsdMode::Rgb, 8, 3, planes.clone());
            s.rle = rle;
            let file = testkit::psd(s);
            for bytes in [file.clone(), slim_of(&file).unwrap()] {
                let d = dec(&bytes).unwrap();
                assert_eq!((d.decoded.width, d.decoded.height), (4, 2));
                for (i, e) in expect.iter().enumerate() {
                    let got = px(&d, i as u32 % 4, i as u32 / 4);
                    assert_eq!(got, [e[0], e[1], e[2], 255], "rle={rle} px {i}");
                }
            }
        }
    }

    #[test]
    fn transparency_from_negative_layer_count() {
        let (mut planes, _) = rgb8_planes();
        planes.extend([0, 50, 100, 150, 200, 250, 255, 128]);
        let mut s = spec(4, 2, PsdMode::Rgb, 8, 4, planes.clone());
        s.transparent = true;
        let file = testkit::psd(s);
        for bytes in [file.clone(), slim_of(&file).unwrap()] {
            let d = dec(&bytes).unwrap();
            assert_eq!(px(&d, 0, 0)[3], 0);
            assert_eq!(px(&d, 1, 0)[3], 50);
            assert_eq!(px(&d, 3, 1)[3], 128);
        }
        let info = probe(&mut Cursor::new(&file), file.len() as u64).unwrap();
        assert_eq!(info.has_alpha, Some(true));

        let file = testkit::psd(spec(4, 2, PsdMode::Rgb, 8, 4, planes));
        let d = dec(&file).unwrap();
        assert!(d.decoded.rgba.chunks(4).all(|p| p[3] == 255));
        let info = probe(&mut Cursor::new(&file), file.len() as u64).unwrap();
        assert_eq!(info.has_alpha, Some(false));
    }

    #[test]
    fn gray16_cmyk_indexed_duotone() {
        // 灰度 16 位：0xFFFF → 255，0 → 0
        let mut p = vec![0xFF; 16];
        p.extend([0; 2]);
        let s = spec(3, 3, PsdMode::Gray, 16, 1, p);
        let d = dec(&testkit::psd(s)).unwrap();
        assert_eq!(px(&d, 0, 0), [255, 255, 255, 255]);
        assert_eq!(px(&d, 2, 2), [0, 0, 0, 255]);

        // CMYK：存的是反向值，255 即无墨 → 白；C 满墨（存 0）、K 无墨 → 青
        let mut planes = vec![255u8; 2 * 4];
        planes[0] = 0; // 第 1 个像素的 C 存 0：满墨
        let d = dec(&testkit::psd(spec(2, 1, PsdMode::Cmyk, 8, 4, planes))).unwrap();
        assert_eq!(px(&d, 1, 0), [255, 255, 255, 255]);
        assert_eq!(px(&d, 0, 0), [0, 255, 255, 255]);

        // 调色板：第 i 项 R=i、G=255-i、B=i/2
        let d = dec(&testkit::psd(spec(
            2,
            1,
            PsdMode::Indexed,
            8,
            1,
            vec![10, 200],
        )))
        .unwrap();
        assert_eq!(px(&d, 0, 0), [10, 245, 5, 255]);
        assert_eq!(px(&d, 1, 0), [200, 55, 100, 255]);
        // 调色板只支持 8 位
        let r = dec(&testkit::psd(spec(
            1,
            1,
            PsdMode::Indexed,
            16,
            1,
            vec![0, 0],
        )));
        assert!(matches!(r, Err(ImagingError::Unsupported)));

        // 双色调：按灰度
        let d = dec(&testkit::psd(spec(
            2,
            1,
            PsdMode::Duotone,
            8,
            1,
            vec![77, 0],
        )))
        .unwrap();
        assert_eq!(px(&d, 0, 0), [77, 77, 77, 255]);
        // 灰度带透明：第 2 个通道
        let mut s = spec(2, 1, PsdMode::Gray, 8, 2, vec![9, 9, 0, 255]);
        s.transparent = true;
        let d = dec(&testkit::psd(s)).unwrap();
        assert_eq!(px(&d, 0, 0), [0, 0, 0, 0]);
        assert_eq!(px(&d, 1, 0), [9, 9, 9, 255]);
    }

    #[test]
    fn depth32_clamps() {
        let vals = [1.5f32, -0.2, 0.5, f32::NAN];
        let plane: Vec<u8> = vals.iter().flat_map(|v| v.to_be_bytes()).collect();
        let d = dec(&testkit::psd(spec(4, 1, PsdMode::Gray, 32, 1, plane))).unwrap();
        assert_eq!(px(&d, 0, 0)[0], 255);
        assert_eq!(px(&d, 1, 0)[0], 0);
        assert_eq!(px(&d, 2, 0)[0], 128);
        assert_eq!(px(&d, 3, 0)[0], 0);
    }

    #[test]
    fn unsupported_modes() {
        let r = dec(&testkit::psd(spec(8, 1, PsdMode::Bitmap, 1, 1, vec![0])));
        assert!(matches!(r, Err(ImagingError::Unsupported)));
        let r = dec(&testkit::psd(spec(1, 1, PsdMode::Lab, 8, 3, vec![0; 3])));
        assert!(matches!(r, Err(ImagingError::Unsupported)));
        let r = dec(&testkit::psd(spec(
            1,
            1,
            PsdMode::Multichannel,
            8,
            2,
            vec![0; 2],
        )));
        assert!(matches!(r, Err(ImagingError::Unsupported)));

        // 压缩方式 2（ZIP）
        let mut f = testkit::psd(spec(1, 1, PsdMode::Rgb, 8, 3, vec![0; 3]));
        let at = f.len() - 3 - 2;
        f[at..at + 2].copy_from_slice(&2u16.to_be_bytes());
        assert!(matches!(dec(&f), Err(ImagingError::Decode(_))));
        assert!(slim_of(&f).is_err());

        // PSB（版本 2）
        let mut f = testkit::psd(spec(1, 1, PsdMode::Rgb, 8, 3, vec![0; 3]));
        f[4..6].copy_from_slice(&2u16.to_be_bytes());
        assert!(dec(&f).is_err());
        assert!(slim_of(&f).is_err());
        assert!(probe(&mut Cursor::new(&f), f.len() as u64).is_none());

        // 不支持的模式也能探测出信息
        let f = testkit::psd(spec(1, 1, PsdMode::Lab, 8, 3, vec![0; 3]));
        let info = probe(&mut Cursor::new(&f), f.len() as u64).unwrap();
        assert_eq!(info.mode, PsdMode::Lab);
        assert_eq!(info.mode.label(), "Lab");
    }

    #[test]
    fn no_merged_is_no_preview() {
        let mut s = spec(1, 1, PsdMode::Rgb, 8, 3, vec![0; 3]);
        s.merged = false;
        let f = testkit::psd(s);
        assert!(matches!(dec(&f), Err(ImagingError::NoPreview)));
        assert!(matches!(
            dec(&slim_of(&f).unwrap()),
            Err(ImagingError::NoPreview)
        ));
        let info = probe(&mut Cursor::new(&f), f.len() as u64).unwrap();
        assert!(!info.has_merged);
        assert_eq!(
            (info.width, info.height, info.channels, info.depth),
            (1, 1, 3, 8)
        );
        assert_eq!(info.mode, PsdMode::Rgb);
        assert_eq!(info.mode.label(), "RGB");

        let f = testkit::psd(spec(1, 1, PsdMode::Rgb, 8, 3, vec![0; 3]));
        assert!(
            probe(&mut Cursor::new(&f), f.len() as u64)
                .unwrap()
                .has_merged
        );
    }

    #[test]
    fn icc_from_resource() {
        let mut icc = vec![7u8; 131]; // 奇数长度，验证补齐
        icc[16..20].copy_from_slice(b"RGB ");
        let mut s = spec(1, 1, PsdMode::Rgb, 8, 3, vec![1, 2, 3]);
        s.icc = Some(icc.clone());
        let f = testkit::psd(s);
        assert_eq!(dec(&f).unwrap().icc, Some(icc.clone()));
        assert_eq!(dec(&slim_of(&f).unwrap()).unwrap().icc, Some(icc.clone()));
        // 公开入口经 rgb_icc_only 带出
        assert_eq!(crate::decode_rgba_icc(&f, u64::MAX).unwrap().icc, Some(icc));
        let f = testkit::psd(spec(1, 1, PsdMode::Rgb, 8, 3, vec![1, 2, 3]));
        assert_eq!(dec(&f).unwrap().icc, None);
    }

    #[test]
    fn public_entry_points_handle_psd() {
        let (planes, _) = rgb8_planes();
        let mut s = spec(4, 2, PsdMode::Rgb, 8, 3, planes);
        s.rle = true;
        let f = testkit::psd(s);
        let d = crate::decode_rgba(&f, u64::MAX).unwrap();
        assert_eq!((d.width, d.height), (4, 2));
        assert_eq!(&d.rgba[..4], &[200, 100, 50, 255]);
        let t = crate::make_thumbnail(&f, 2).unwrap();
        assert_eq!((t.width, t.height), (2, 1));
        assert!(matches!(
            crate::decode_rgba(&f, 7),
            Err(ImagingError::TooLarge)
        ));
    }

    /// 把样本的图层段换成 `section`（不含段长字段）。
    fn with_layer_section(f: &[u8], section: &[u8]) -> Vec<u8> {
        let be32 = |at: usize| u32::from_be_bytes(f[at..at + 4].try_into().unwrap()) as usize;
        let res_at = 26 + 4 + be32(26);
        let lm_at = res_at + 4 + be32(res_at);
        let mut g = f[..lm_at].to_vec();
        g.extend_from_slice(&(section.len() as u32).to_be_bytes());
        g.extend_from_slice(section);
        g.extend_from_slice(&f[lm_at + 4 + be32(lm_at)..]);
        g
    }

    fn block(sig: &[u8; 4], key: &[u8; 4], len: u32, data: &[u8]) -> Vec<u8> {
        let mut v = sig.to_vec();
        v.extend_from_slice(key);
        v.extend_from_slice(&len.to_be_bytes());
        v.extend_from_slice(data);
        v
    }

    /// 图层信息长度为 0、全局蒙版 4 字节，然后是给定的附加信息块。
    fn lr_section(blocks: &[Vec<u8>]) -> Vec<u8> {
        let mut v = 0u32.to_be_bytes().to_vec();
        v.extend_from_slice(&4u32.to_be_bytes());
        v.extend_from_slice(&[0; 4]);
        for b in blocks {
            v.extend_from_slice(b);
        }
        v
    }

    fn gray16_alpha_sample() -> Vec<u8> {
        // 2×1 灰度 16 位，2 通道：灰度全 0xFFFF，透明度 0 与 0xFFFF
        let mut planes = vec![0xFF; 4];
        planes.extend([0, 0, 0xFF, 0xFF]);
        testkit::psd(spec(2, 1, PsdMode::Gray, 16, 2, planes))
    }

    #[test]
    fn lr16_block_gives_transparency() {
        let base = gray16_alpha_sample();
        for key in [b"Lr16", b"Lr32"] {
            let sec = lr_section(&[
                block(b"8BIM", b"Patt", 4, &[1, 2, 3, 4]),
                block(b"8B64", b"FMsk", 2, &[0, 0]),
                block(b"8BIM", key, 4, &[0xFF, 0xFF, 0, 0]),
            ]);
            let f = with_layer_section(&base, &sec);
            for bytes in [f.clone(), slim_of(&f).unwrap()] {
                let d = dec(&bytes).unwrap();
                assert_eq!(px(&d, 0, 0)[3], 0, "{key:?}");
                assert_eq!(px(&d, 1, 0), [255, 255, 255, 255], "{key:?}");
            }
            let info = probe(&mut Cursor::new(&f), f.len() as u64).unwrap();
            assert_eq!(info.has_alpha, Some(true));
        }
        // Lr16 里图层数非负：不透明
        let sec = lr_section(&[block(b"8BIM", b"Lr16", 2, &[0, 3])]);
        let f = with_layer_section(&base, &sec);
        assert_eq!(px(&dec(&f).unwrap(), 0, 0)[3], 255);
    }

    #[test]
    fn malformed_extra_blocks_are_opaque() {
        let base = gray16_alpha_sample();
        let t = Instant::now();
        let cases = [
            // 前一个块长度越界：停下，不再找 Lr16
            lr_section(&[
                block(b"8BIM", b"Patt", u32::MAX, &[]),
                block(b"8BIM", b"Lr16", 2, &[0xFF, 0xFF]),
            ]),
            // 签名不对
            lr_section(&[block(b"XXXX", b"Lr16", 2, &[0xFF, 0xFF])]),
            // Lr16 数据不足 2 字节
            lr_section(&[block(b"8BIM", b"Lr16", 0, &[])]),
            // 全局蒙版长度越界
            {
                let mut v = 0u32.to_be_bytes().to_vec();
                v.extend_from_slice(&u32::MAX.to_be_bytes());
                v
            },
            // 超过 64 个块之后才出现 Lr16
            lr_section(
                &(0..64)
                    .map(|_| block(b"8BIM", b"Patt", 0, &[]))
                    .chain([block(b"8BIM", b"Lr16", 2, &[0xFF, 0xFF])])
                    .collect::<Vec<_>>(),
            ),
        ];
        for (k, sec) in cases.iter().enumerate() {
            let f = with_layer_section(&base, sec);
            let d = dec(&f).unwrap();
            assert_eq!(px(&d, 0, 0)[3], 255, "case {k}");
            assert_eq!(px(&dec(&slim_of(&f).unwrap()).unwrap(), 0, 0)[3], 255);
            let info = probe(&mut Cursor::new(&f), f.len() as u64).unwrap();
            assert_eq!(info.has_alpha, Some(false), "case {k}");
        }
        // 63 个块之后的 Lr16 仍能找到
        let sec = lr_section(
            &(0..63)
                .map(|_| block(b"8BIM", b"Patt", 0, &[]))
                .chain([block(b"8BIM", b"Lr16", 2, &[0xFF, 0xFF])])
                .collect::<Vec<_>>(),
        );
        let f = with_layer_section(&base, &sec);
        assert_eq!(px(&dec(&f).unwrap(), 0, 0)[3], 0);
        assert!(t.elapsed() < Duration::from_millis(50));
    }

    #[test]
    fn transparent_composite_is_unmatted_from_white() {
        // 3 个像素：c=191 a=128（原色约 127）；a=0；a=255
        let planes = vec![
            191, 10, 200, // R
            191, 20, 100, // G
            255, 30, 50, // B
            128, 0, 255, // A
        ];
        let mut s = spec(3, 1, PsdMode::Rgb, 8, 4, planes);
        s.transparent = true;
        let d = dec(&testkit::psd(s)).unwrap();
        let p0 = px(&d, 0, 0);
        assert!((126..=128).contains(&p0[0]), "{p0:?}");
        assert!((126..=128).contains(&p0[1]), "{p0:?}");
        assert_eq!(p0[2], 255);
        assert_eq!(p0[3], 128);
        assert_eq!(px(&d, 1, 0), [0, 0, 0, 0]);
        assert_eq!(px(&d, 2, 0), [200, 100, 50, 255]);
        // 比白底还暗的值夹到 0
        let mut s = spec(1, 1, PsdMode::Rgb, 8, 4, vec![0, 0, 0, 10]);
        s.transparent = true;
        assert_eq!(px(&dec(&testkit::psd(s)).unwrap(), 0, 0), [0, 0, 0, 10]);
    }

    #[test]
    fn long_color_mode_data_skipped_unless_indexed() {
        let base = testkit::psd(spec(1, 1, PsdMode::Rgb, 8, 3, vec![1, 2, 3]));
        let mut f = base[..26].to_vec();
        f.extend_from_slice(&1000u32.to_be_bytes());
        f.resize(f.len() + 1000, 9);
        f.extend_from_slice(&base[30..]);
        assert_eq!(px(&dec(&f).unwrap(), 0, 0), [1, 2, 3, 255]);
        let sl = slim_of(&f).unwrap();
        assert_eq!(&sl[26..30], &0u32.to_be_bytes());
        assert_eq!(px(&dec(&sl).unwrap(), 0, 0), [1, 2, 3, 255]);
        assert!(probe(&mut Cursor::new(&f), f.len() as u64).is_some());

        // 调色板图必须正好 768 字节
        let idx = testkit::psd(spec(1, 1, PsdMode::Indexed, 8, 1, vec![0]));
        for n in [767u32, 769] {
            let mut f = idx[..26].to_vec();
            f.extend_from_slice(&n.to_be_bytes());
            f.resize(f.len() + n as usize, 0);
            f.extend_from_slice(&idx[30 + 768..]);
            assert!(slim_of(&f).is_err(), "{n}");
            assert!(dec(&f).is_err(), "{n}");
        }
    }

    struct Counting<R> {
        inner: R,
        read: u64,
    }
    impl<R: Read> Read for Counting<R> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.inner.read(buf)?;
            self.read += n as u64;
            Ok(n)
        }
    }
    impl<R: Seek> Seek for Counting<R> {
        fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
            self.inner.seek(pos)
        }
    }

    /// 找到合成图（压缩方式字段）起点与资源段长度。
    fn offsets(f: &[u8]) -> (usize, usize) {
        let be32 = |at: usize| u32::from_be_bytes(f[at..at + 4].try_into().unwrap()) as usize;
        let cmd_at = 26;
        let res_at = cmd_at + 4 + be32(cmd_at);
        let res_len = be32(res_at);
        let lm_at = res_at + 4 + res_len;
        (lm_at + 4 + be32(lm_at), res_len)
    }

    #[test]
    fn slim_skips_layers() {
        let (planes, _) = rgb8_planes();
        let mut s = spec(4, 2, PsdMode::Rgb, 8, 3, planes);
        s.rle = true;
        s.layer_bytes = 50_000_000;
        let f = testkit::psd(s);
        let (data_at, res_len) = offsets(&f);
        let composite = f.len() - data_at;
        let mut r = Counting {
            inner: Cursor::new(&f),
            read: 0,
        };
        let slimmed = slim(&mut r, f.len() as u64).unwrap();
        assert!(
            r.read <= (composite + res_len + 64) as u64,
            "读了 {} 字节",
            r.read
        );
        assert!(slimmed.len() < 1000);
        let a = dec(&slimmed).unwrap();
        let b = dec(&f).unwrap();
        assert_eq!(a.decoded.rgba, b.decoded.rgba);
        assert_eq!(a.icc, b.icc);
    }

    #[test]
    fn slim_rejects_lengths_beyond_file() {
        let t = Instant::now();
        let base = testkit::psd(spec(2, 2, PsdMode::Rgb, 8, 3, vec![0; 12]));
        let be32 =
            |f: &[u8], at: usize| u32::from_be_bytes(f[at..at + 4].try_into().unwrap()) as usize;
        let res_at = 26 + 4 + be32(&base, 26);
        let lm_at = res_at + 4 + be32(&base, res_at);

        // 资源段长度 u32::MAX
        let mut f = base.clone();
        f[res_at..res_at + 4].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(slim_of(&f).is_err());
        assert!(dec(&f).is_err());
        assert!(probe(&mut Cursor::new(&f), f.len() as u64).is_none());

        // 图层段长度超出文件
        let mut f = base.clone();
        let n = f.len() as u32;
        f[lm_at..lm_at + 4].copy_from_slice(&n.to_be_bytes());
        assert!(slim_of(&f).is_err());
        assert!(dec(&f).is_err());

        // 色彩模式数据长度超出文件
        let mut f = base.clone();
        f[26..30].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(slim_of(&f).is_err());

        // 合成图估算超出剩余字节：头部宽高写成 30000×30000（原始与 RLE 各一）
        for rle in [false, true] {
            let mut s = spec(2, 2, PsdMode::Rgb, 8, 3, vec![0; 12]);
            s.rle = rle;
            let mut f = testkit::psd(s);
            f[14..18].copy_from_slice(&30000u32.to_be_bytes());
            f[18..22].copy_from_slice(&30000u32.to_be_bytes());
            assert!(slim_of(&f).is_err(), "rle={rle}");
            assert!(dec(&f).is_err(), "rle={rle}");
        }

        // 截断的合成图
        let f = &base[..base.len() - 1];
        assert!(slim_of(f).is_err());
        assert!(dec(f).is_err());

        assert!(t.elapsed() < Duration::from_millis(50), "{:?}", t.elapsed());
    }

    #[test]
    fn rle_row_overrun_is_error() {
        // 1 通道灰度 4×1：手工写 RLE 行
        let mk = |row: &[u8], count: u16| {
            let mut s = spec(4, 1, PsdMode::Gray, 8, 1, vec![]);
            s.rle = false;
            let mut f = testkit::psd(s);
            let at = f.len() - 2;
            f.truncate(at);
            f.extend_from_slice(&1u16.to_be_bytes());
            f.extend_from_slice(&count.to_be_bytes());
            f.extend_from_slice(row);
            f
        };
        // 正好 4 字节：可解
        let ok = mk(&[3, 1, 2, 3, 4], 5);
        assert_eq!(&dec(&ok).unwrap().decoded.rgba[..4], &[1, 1, 1, 255]);
        // 重复包解出 5 字节 > 行宽 4
        let f = mk(&[0xFC, 9], 2);
        assert!(matches!(dec(&f), Err(ImagingError::Decode(_))));
        // 字面包超出行宽
        let f = mk(&[4, 1, 2, 3, 4, 5], 6);
        assert!(matches!(dec(&f), Err(ImagingError::Decode(_))));
        // 解出的字节不足一行
        let f = mk(&[1, 1, 2, 0x80], 4);
        assert!(matches!(dec(&f), Err(ImagingError::Decode(_))));
        // 字面包长度超出本行输入
        let f = mk(&[3, 1, 2], 3);
        assert!(matches!(dec(&f), Err(ImagingError::Decode(_))));
        // 行长表总和超过剩余字节
        let f = mk(&[3, 1, 2, 3, 4], 200);
        assert!(dec(&f).is_err());
        assert!(slim_of(&f).is_err());
    }

    #[test]
    fn resources_over_16mb_are_skipped() {
        let mut icc = vec![0u8; 64];
        icc[16..20].copy_from_slice(b"RGB ");
        let mut s = spec(1, 1, PsdMode::Rgb, 8, 3, vec![5, 6, 7]);
        s.icc = Some(icc);
        s.merged = false;
        let f = testkit::psd(s);
        let res_at = 26 + 4;
        let res_len = u32::from_be_bytes(f[res_at..res_at + 4].try_into().unwrap()) as usize;
        let pad = 17 * 1024 * 1024 - res_len;
        let mut g = f[..res_at].to_vec();
        g.extend_from_slice(&((res_len + pad) as u32).to_be_bytes());
        g.extend_from_slice(&f[res_at + 4..res_at + 4 + res_len]);
        g.resize(g.len() + pad, 0);
        g.extend_from_slice(&f[res_at + 4 + res_len..]);

        let slimmed = slim_of(&g).unwrap();
        assert!(slimmed.len() < 1000);
        let d = dec(&slimmed).unwrap();
        assert_eq!(d.icc, None);
        assert_eq!(px(&d, 0, 0), [5, 6, 7, 255]);
        let info = probe(&mut Cursor::new(&g), g.len() as u64).unwrap();
        assert!(info.has_merged);
    }

    #[test]
    #[ignore]
    fn big_layer_section_timing() {
        use std::io::Write;
        let (w, h) = (6000u32, 4000u32);
        let planes: Vec<u8> = (0..3 * w * h).map(|i| ((i / 7) % 251) as u8).collect();
        let mut s = spec(w, h, PsdMode::Rgb, 8, 3, planes);
        s.rle = true;
        let f = testkit::psd(s);
        let (data_at, _) = offsets(&f);
        let lm_at = {
            let be32 = |at: usize| u32::from_be_bytes(f[at..at + 4].try_into().unwrap()) as usize;
            let res_at = 26 + 4 + be32(26);
            res_at + 4 + be32(res_at)
        };
        let extra: u64 = 500 * 1024 * 1024;
        let path =
            std::env::temp_dir().join(format!("glance-psd-timing-{}.psd", std::process::id()));
        {
            let mut file = std::fs::File::create(&path).unwrap();
            let lm_len = u32::from_be_bytes(f[lm_at..lm_at + 4].try_into().unwrap()) as u64 + extra;
            let li_len =
                u32::from_be_bytes(f[lm_at + 4..lm_at + 8].try_into().unwrap()) as u64 + extra;
            file.write_all(&f[..lm_at]).unwrap();
            file.write_all(&(lm_len as u32).to_be_bytes()).unwrap();
            file.write_all(&(li_len as u32).to_be_bytes()).unwrap();
            file.write_all(&f[lm_at + 8..data_at]).unwrap();
            file.seek(SeekFrom::Current(extra as i64)).unwrap();
            file.write_all(&f[data_at..]).unwrap();
        }
        let t = Instant::now();
        let mut file = std::fs::File::open(&path).unwrap();
        let len = file.metadata().unwrap().len();
        let slimmed = slim(&mut file, len).unwrap();
        let t_slim = t.elapsed();
        let d = dec(&slimmed).unwrap();
        let total = t.elapsed();
        std::fs::remove_file(&path).unwrap();
        println!(
            "文件 {} MB，精简后 {} MB；slim {:?}，slim + decode {:?}",
            len / 1_000_000,
            slimmed.len() / 1_000_000,
            t_slim,
            total
        );
        assert_eq!((d.decoded.width, d.decoded.height), (w, h));
        assert!(total < Duration::from_secs(2));
    }
}
