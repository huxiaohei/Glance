//! 查询条件模型与求值（属性、标注、文字、颜色、相似）与排序。

use super::model::{F_AI, F_ALPHA, F_ANIMATED, F_GPS, Fmt, Folded, Index, Rec, RootKind, Stage};
use super::text::{Haystack, Terms, fold, parse, score};
use crate::catalog::registry::FileId;
use crate::library::model::LibraryId;
use glance_imaging as gi;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::path::PathBuf;

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Scope {
    Folder,
    All,
    Lib {
        id: LibraryId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dir: Option<String>,
    },
}

#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum TagMode {
    All,
    Any,
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum TagsCond {
    Names { names: Vec<String>, mode: TagMode },
    None { none: bool },
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum ColorTarget {
    Hex { hex: String },
    Preset { preset: String },
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ColorCond {
    pub target: ColorTarget,
    pub closeness: f64,
    pub min_share: f64,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SizeCond {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short: Option<[Option<u32>; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub long: Option<[Option<u32>; 2]>,
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum OrientCond {
    Shape { shape: Shape },
    Ratio { ratio: String },
}

#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Shape {
    Landscape,
    Portrait,
    Square,
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum RatingCond {
    Min { min: u8 },
    None { none: bool },
}

#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum TimeField {
    Collected,
    Shot,
    Mtime,
}

#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    #[serde(rename = "today")]
    Today,
    #[serde(rename = "7d")]
    D7,
    #[serde(rename = "30d")]
    D30,
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum TimeCond {
    Preset {
        field: TimeField,
        preset: Preset,
    },
    Range {
        field: TimeField,
        from: Option<String>,
        to: Option<String>,
    },
}

#[derive(Deserialize, Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MoreCond {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alpha: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub animated: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gps: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domains: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<[Option<u64>; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cameras: Option<Vec<String>>,
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub enum SimilarCond {
    Id { id: FileId, label: String },
    Probe { probe: u32, label: String },
}

#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SearchQuery {
    pub text: String,
    pub scope: Scope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<TagsCond>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colors: Option<Vec<ColorCond>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formats: Option<Vec<Fmt>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<SizeCond>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orient: Option<OrientCond>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<RatingCond>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<TimeCond>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more: Option<MoreCond>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub similar: Option<SimilarCond>,
}

/// `tz_offset_min`：当地比 UTC 快的分钟数（中国 +480）。
#[derive(Clone, Copy, Debug)]
pub struct Clock {
    pub now_ms: i64,
    pub tz_offset_min: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub rel_idx: u32,
    pub score: u32,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Eval {
    pub hits: Vec<Hit>,
    pub pending: u32,
}

const DAY_MS: i64 = 86_400_000;
const MIN_MS: i64 = 60_000;

/// 时间条件换算好的区间（在该字段自己的时间轴上，左闭右开）。
#[derive(Clone, Copy, Debug)]
struct TimeBounds {
    field: TimeField,
    lo: Option<i64>,
    hi: Option<i64>,
}

/// 相似查询的参照图，由调用方（按 `SimilarCond` 取到特征后）填好。
/// `exclude`：参照图自己所在索引的根目录与它在该索引里的相对路径（索引里只有路径，没有 `FileId`，
/// 调用方用注册表换算），不出现在结果里；别的索引里相同相对路径的图不受影响。
#[derive(Clone, Debug)]
pub struct SimilarTarget {
    pub hash: (u64, u64),
    pub aspect: f32,
    pub palette: gi::Palette,
    pub exclude: Option<(PathBuf, String)>,
}

/// 相似结果至多这么多张。
pub const SIMILAR_LIMIT: usize = 500;
/// 相似时 `Hit.score = SIMILAR_BASE - d`。
const SIMILAR_BASE: u32 = 1000;

/// 一个换算好的颜色条件；目标写错（无法解析的色值或预设名）时 `target` 为 `None`，永不命中。
struct ColorGate {
    target: Option<gi::ColorTarget>,
    closeness: f32,
    min_share: f32,
}

pub struct Compiled {
    q: SearchQuery,
    colors: Vec<ColorGate>,
    similar: Option<SimilarTarget>,
    terms: Terms,
    time: Option<TimeBounds>,
    tag_names: Vec<String>,
    cameras: Vec<String>,
    domains: Vec<String>,
    needs_meta: bool,
    needs_annot: bool,
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// "YYYY-MM-DD" → 当日零点的墙上毫秒；不合法为 `None`。
fn parse_date(s: &str) -> Option<i64> {
    let mut it = s.split('-');
    let (y, m, d) = (it.next()?, it.next()?, it.next()?);
    if it.next().is_some() || y.len() != 4 || m.len() != 2 || d.len() != 2 {
        return None;
    }
    let (y, m, d): (i64, i64, i64) = (y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let dim = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if !(1..=dim).contains(&d) {
        return None;
    }
    Some(days_from_civil(y, m, d) * DAY_MS)
}

fn time_bounds(t: &TimeCond, clock: Clock) -> TimeBounds {
    let off = clock.tz_offset_min as i64 * MIN_MS;
    let (field, lo_wall, hi_wall) = match t {
        TimeCond::Preset { field, preset } => {
            let today = (clock.now_ms + off).div_euclid(DAY_MS) * DAY_MS;
            let back = match preset {
                Preset::Today => 0,
                Preset::D7 => 6,
                Preset::D30 => 29,
            };
            (*field, Some(today - back * DAY_MS), None)
        }
        TimeCond::Range { field, from, to } => (
            *field,
            from.as_deref().and_then(parse_date),
            to.as_deref().and_then(parse_date).map(|d| d + DAY_MS),
        ),
    };
    // 拍摄时间本身就是墙上毫秒；收集与修改时间是纪元毫秒。
    let shift = if field == TimeField::Shot { 0 } else { off };
    TimeBounds {
        field,
        lo: lo_wall.map(|v| v - shift),
        hi: hi_wall.map(|v| v - shift),
    }
}

/// `#rgb` 或 `#rrggbb`（`#` 可省）。
fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let h = s.trim().trim_start_matches('#');
    if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let v = |i: usize, n: usize| u8::from_str_radix(&h[i..i + n], 16).ok();
    match h.len() {
        3 => Some([v(0, 1)? * 17, v(1, 1)? * 17, v(2, 1)? * 17]),
        6 => Some([v(0, 2)?, v(2, 2)?, v(4, 2)?]),
        _ => None,
    }
}

fn color_gate(c: &ColorCond) -> ColorGate {
    let target = match &c.target {
        ColorTarget::Hex { hex } => {
            parse_hex(hex).map(|rgb| gi::ColorTarget::Exact(gi::srgb_to_oklab(rgb)))
        }
        ColorTarget::Preset { preset } => {
            serde_json::from_value::<gi::Preset>(serde_json::Value::String(preset.clone()))
                .ok()
                .map(gi::ColorTarget::Preset)
        }
    };
    ColorGate {
        target,
        closeness: c.closeness.clamp(0.0, 1.0) as f32,
        min_share: c.min_share.clamp(0.0, 1.0) as f32,
    }
}

pub fn compile(q: &SearchQuery, clock: Clock) -> Compiled {
    compile_with(q, clock, None)
}

/// 同 `compile`，另带相似参照图。`q.similar` 与 `similar` 要一致：有一个就都得有，
/// 参照图取不到时调用方自己处理（不要只传 `q.similar`）。
pub fn compile_with(q: &SearchQuery, clock: Clock, similar: Option<SimilarTarget>) -> Compiled {
    let time = q.time.as_ref().map(|t| time_bounds(t, clock));
    let more = q.more.clone().unwrap_or_default();
    let needs_meta = q.formats.is_some()
        || q.size.is_some()
        || q.orient.is_some()
        || time.is_some_and(|t| t.field == TimeField::Shot)
        || more.alpha == Some(true)
        || more.animated == Some(true)
        || more.gps == Some(true)
        || more.ai == Some(true)
        || more.cameras.is_some();
    let needs_annot = q.tags.is_some()
        || q.rating.is_some()
        || time.is_some_and(|t| t.field == TimeField::Collected)
        || more.source == Some(true)
        || more.domains.is_some();
    let tag_names = match &q.tags {
        Some(TagsCond::Names { names, .. }) => names.iter().map(|n| fold(n)).collect(),
        _ => Vec::new(),
    };
    Compiled {
        colors: q.colors.iter().flatten().take(3).map(color_gate).collect(),
        similar,
        terms: parse(&q.text),
        time,
        tag_names,
        cameras: more.cameras.iter().flatten().map(|c| fold(c)).collect(),
        domains: more.domains.iter().flatten().map(|d| fold(d)).collect(),
        needs_meta,
        needs_annot,
        q: q.clone(),
    }
}

fn in_range<T: PartialOrd + Copy>(v: T, r: &[Option<T>; 2]) -> bool {
    r[0].is_none_or(|lo| v >= lo) && r[1].is_none_or(|hi| v <= hi)
}

pub(crate) fn under(rel: &str, prefix: &str) -> bool {
    let p = prefix.trim_end_matches('/');
    p.is_empty() || (rel.len() > p.len() && rel.starts_with(p) && rel.as_bytes()[p.len()] == b'/')
}

fn tag_matches(t: &str, name: &str) -> bool {
    t == name || (t.len() > name.len() && t.starts_with(name) && t.as_bytes()[name.len()] == b'/')
}

fn orient_ok(o: &OrientCond, w: u64, h: u64) -> bool {
    if w == 0 || h == 0 {
        return false;
    }
    match o {
        OrientCond::Shape { shape } => match shape {
            Shape::Square => h * 98 <= w * 100 && w * 100 <= h * 102,
            Shape::Landscape => w * 100 > h * 102,
            Shape::Portrait => w * 100 < h * 98,
        },
        OrientCond::Ratio { ratio } => {
            let Some((a, b)) = ratio.split_once(':') else {
                return false;
            };
            let (Ok(a), Ok(b)) = (a.parse::<u64>(), b.parse::<u64>()) else {
                return false;
            };
            // |w/h - a/b| <= 2% * a/b
            (w * b).abs_diff(a * h) * 50 <= a * h
        }
    }
}

fn annot_ok(c: &Compiled, ix: &Index, rec: &Rec, f: &Folded) -> bool {
    let a = ix.annots.get(&rec.rel);
    if let Some(r) = &c.q.rating {
        let v = a.and_then(|a| a.rating);
        let ok = match r {
            RatingCond::Min { min } => v.is_some_and(|v| v >= *min),
            RatingCond::None { none: true } => v.is_none(),
            RatingCond::None { none: false } => true,
        };
        if !ok {
            return false;
        }
    }
    if let Some(t) = &c.q.tags {
        let tags = &f.tags;
        let ok = match t {
            TagsCond::None { none: true } => tags.is_empty(),
            TagsCond::None { none: false } => true,
            TagsCond::Names { mode, .. } => {
                let has = |n: &String| tags.iter().any(|t| tag_matches(t, n));
                match mode {
                    TagMode::All => c.tag_names.iter().all(has),
                    TagMode::Any => c.tag_names.iter().any(has),
                }
            }
        };
        if !ok {
            return false;
        }
    }
    let more = c.q.more.as_ref();
    if more.is_some_and(|m| m.source == Some(true)) {
        let has = |s: &Option<String>| s.as_deref().is_some_and(|s| !s.is_empty());
        if !a.is_some_and(|a| has(&a.source_page) || has(&a.source_image)) {
            return false;
        }
    }
    if !c.domains.is_empty() {
        let hit = f.hosts.iter().any(|h| {
            c.domains
                .iter()
                .any(|d| h == d || h.strip_suffix(d.as_str()).is_some_and(|p| p.ends_with('.')))
        });
        if !hit {
            return false;
        }
    }
    true
}

fn time_ok(t: &TimeBounds, ix: &Index, rec: &Rec) -> bool {
    let v = match t.field {
        TimeField::Collected => ix.annots.get(&rec.rel).and_then(|a| a.collected_ms),
        TimeField::Shot => rec.shot_ms,
        TimeField::Mtime => Some(rec.mtime_ms),
    };
    v.is_some_and(|v| t.lo.is_none_or(|lo| v >= lo) && t.hi.is_none_or(|hi| v < hi))
}

fn meta_ok(c: &Compiled, ix: &Index, rec: &Rec, cam_ids: &[u16]) -> bool {
    if let Some(f) = &c.q.formats
        && !rec.fmt.is_some_and(|x| f.contains(&x))
    {
        return false;
    }
    if let Some(s) = &c.q.size {
        let (w, h) = (rec.w, rec.h);
        if w == 0 || h == 0 {
            return false;
        }
        if s.short.is_some_and(|r| !in_range(w.min(h), &r))
            || s.long.is_some_and(|r| !in_range(w.max(h), &r))
        {
            return false;
        }
    }
    if let Some(o) = &c.q.orient
        && !orient_ok(o, rec.w as u64, rec.h as u64)
    {
        return false;
    }
    if let Some(t) = &c.time
        && t.field == TimeField::Shot
        && !time_ok(t, ix, rec)
    {
        return false;
    }
    if let Some(m) = &c.q.more {
        for (want, flag) in [
            (m.alpha, F_ALPHA),
            (m.animated, F_ANIMATED),
            (m.gps, F_GPS),
            (m.ai, F_AI),
        ] {
            if want == Some(true) && rec.flags & flag == 0 {
                return false;
            }
        }
        if !cam_ids.is_empty() && !cam_ids.contains(&rec.camera) {
            return false;
        }
    }
    true
}

/// 把记录的主色填进复用的 `Palette`（不新分配）。
fn fill_palette(p: &mut gi::Palette, rec: &Rec) {
    p.swatches.clear();
    p.swatches
        .extend(rec.colors.iter().map(|&(lab, share)| gi::Swatch {
            lab: gi::unpack_lab(lab),
            share: f32::from(share) / 255.0,
        }));
    p.alpha_share = f32::from(rec.alpha_share) / 255.0;
}

pub(super) fn palette_of(rec: &Rec) -> gi::Palette {
    let mut p = gi::Palette {
        swatches: Vec::new(),
        alpha_share: 0.0,
    };
    fill_palette(&mut p, rec);
    p
}

fn colors_ok(c: &Compiled, p: &mut gi::Palette, rec: &Rec) -> bool {
    if c.colors.is_empty() {
        return true;
    }
    fill_palette(p, rec);
    c.colors.iter().all(|g| {
        g.target
            .as_ref()
            .is_some_and(|t| gi::color_matches(p, t, g.closeness, g.min_share))
    })
}

fn aspect_of(rec: &Rec) -> f32 {
    if rec.h == 0 {
        0.0
    } else {
        rec.w as f32 / rec.h as f32
    }
}

/// 两张图主色板的距离：本图每个主色按占比加权，取到对方最近主色的色差。
fn palette_gap(a: &gi::Palette, b: &gi::Palette) -> f32 {
    if b.swatches.is_empty() {
        return 0.0;
    }
    a.swatches
        .iter()
        .map(|s| {
            let near = b
                .swatches
                .iter()
                .map(|t| gi::delta_e(s.lab, t.lab))
                .fold(f32::MAX, f32::min);
            s.share * near
        })
        .sum()
}

fn text_score(c: &Compiled, f: &Folded) -> Option<u32> {
    if c.terms.must.is_empty() && c.terms.not.is_empty() {
        return Some(0);
    }
    let ns: Vec<&str> = f.note_source.iter().map(String::as_str).collect();
    score(
        &c.terms,
        &Haystack {
            name: &f.name,
            dir: &f.dir,
            tags: &f.tags,
            note_source: &ns,
            prompt: &f.prompt,
            pinyin_name: &f.pinyin_name,
            pinyin_dir: &f.pinyin_dir,
            pinyin_tags: &f.pinyin_tags,
        },
    )
}

pub fn eval_index(ix: &Index, c: &Compiled, dir_prefix: Option<&str>, exclude: &[String]) -> Eval {
    eval_scoped(ix, c, dir_prefix, exclude, false)
}

/// 同 [`eval_index`]；`direct` 为真时只看前缀（没有前缀时是根）的直接下级。
pub fn eval_scoped(
    ix: &Index,
    c: &Compiled,
    dir_prefix: Option<&str>,
    exclude: &[String],
    direct: bool,
) -> Eval {
    let mut out = Eval::default();
    let parent = dir_prefix.unwrap_or("").trim_end_matches('/');
    if c.needs_annot && matches!(ix.kind, RootKind::Dir) {
        // 库外的图没有标注：任何标注条件（含“没有标签”）都不命中。
        return out;
    }
    // 相机字典按查询折一次，记录上只比序号。
    let cam_ids: Vec<u16> = if c.cameras.is_empty() {
        Vec::new()
    } else {
        ix.cameras
            .iter()
            .enumerate()
            .filter(|(_, n)| c.cameras.contains(&fold(n)))
            .map(|(i, _)| i as u16 + 1)
            .collect()
    };
    let cam_cond = !c.cameras.is_empty();
    let mut pal = gi::Palette {
        swatches: Vec::with_capacity(8),
        alpha_share: 0.0,
    };
    for (i, rec) in ix.recs.iter().enumerate() {
        if dir_prefix.is_some_and(|p| !under(&rec.rel, p)) {
            continue;
        }
        if exclude.iter().any(|p| under(&rec.rel, p)) {
            continue;
        }
        if direct && rec.rel.rsplit_once('/').map_or("", |(d, _)| d) != parent {
            continue;
        }
        if c.similar
            .as_ref()
            .and_then(|s| s.exclude.as_ref())
            .is_some_and(|(root, rel)| *root == ix.root && *rel == rec.rel)
        {
            continue;
        }
        if c.q
            .more
            .as_ref()
            .and_then(|m| m.bytes)
            .is_some_and(|r| !in_range(rec.size, &r))
        {
            continue;
        }
        if let Some(t) = &c.time
            && t.field != TimeField::Shot
            && !time_ok(t, ix, rec)
        {
            continue;
        }
        let f = &ix.folded[i];
        if !annot_ok(c, ix, rec, f) {
            continue;
        }
        let Some(sc) = text_score(c, f) else {
            continue;
        };
        let feat = !c.colors.is_empty() || c.similar.is_some();
        if (c.needs_meta || feat) && rec.stage == Stage::Listed {
            out.pending += 1;
            continue;
        }
        if c.needs_meta {
            // 读不出特征的图元数据照常判。
            if cam_cond && cam_ids.is_empty() {
                continue;
            }
            if !meta_ok(c, ix, rec, &cam_ids) {
                continue;
            }
        }
        let mut sc = sc;
        if feat {
            match rec.stage {
                // 特征还没建（或读不出）：不命中，计入“尚未建好”。
                Stage::Listed | Stage::Meta | Stage::Unreadable => {
                    out.pending += 1;
                    continue;
                }
                Stage::Featured => {}
            }
            if let Some(s) = &c.similar {
                // 平的图没有指纹，不算相似。
                let Some(h) = rec.hash else { continue };
                let d = gi::pair_distance(s.hash, h);
                if d > gi::SIMILAR_MAX {
                    continue;
                }
                sc = SIMILAR_BASE - d;
            }
            if !colors_ok(c, &mut pal, rec) {
                continue;
            }
        }
        out.hits.push(Hit {
            rel_idx: i as u32,
            score: sc,
        });
    }
    out
}

/// 自然序比较：数字段按数值，其余按字节；入参应已规范化（`fold`），这里不分配。
pub(super) fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.as_bytes(), b.as_bytes());
    while let (Some(&p), Some(&q)) = (x.first(), y.first()) {
        if p.is_ascii_digit() && q.is_ascii_digit() {
            let n = |s: &[u8]| s.iter().take_while(|c| c.is_ascii_digit()).count();
            let (i, j) = (n(x), n(y));
            let (dx, dy) = (&x[..i], &y[..j]);
            let (tx, ty) = (
                &dx[dx.iter().take_while(|&&c| c == b'0').count()..],
                &dy[dy.iter().take_while(|&&c| c == b'0').count()..],
            );
            let o = tx.len().cmp(&ty.len()).then_with(|| tx.cmp(ty));
            if o != Ordering::Equal {
                return o;
            }
            (x, y) = (&x[i..], &y[j..]);
        } else {
            if p != q {
                return p.cmp(&q);
            }
            (x, y) = (&x[1..], &y[1..]);
        }
    }
    x.len().cmp(&y.len())
}

/// 排序：相似时按距离升序（`score` 降序）→ 宽高比之差 → 主色加权色差，至多 `SIMILAR_LIMIT` 张；
/// 否则按相关度降序，同分按文件名自然序（再按相对路径）。`hits` 来自同一个 `ix`。
pub fn rank(ix: &Index, c: &Compiled, hits: &mut Vec<Hit>) {
    // 文件名取索引里已规范化的那份，比较时不分配。
    let name_cmp = |a: &Hit, b: &Hit| {
        let (ia, ib) = (a.rel_idx as usize, b.rel_idx as usize);
        natural_cmp(&ix.folded[ia].name, &ix.folded[ib].name)
            .then_with(|| ix.recs[ia].rel.cmp(&ix.recs[ib].rel))
    };
    let Some(s) = &c.similar else {
        hits.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| name_cmp(a, b)));
        return;
    };
    let mut keyed: Vec<(Hit, f32, f32)> = hits
        .iter()
        .map(|&h| {
            let r = &ix.recs[h.rel_idx as usize];
            (
                h,
                (aspect_of(r) - s.aspect).abs(),
                palette_gap(&palette_of(r), &s.palette),
            )
        })
        .collect();
    keyed.sort_by(|a, b| {
        b.0.score
            .cmp(&a.0.score)
            .then_with(|| a.1.total_cmp(&b.1))
            .then_with(|| a.2.total_cmp(&b.2))
            .then_with(|| name_cmp(&a.0, &b.0))
    });
    keyed.truncate(SIMILAR_LIMIT);
    *hits = keyed.into_iter().map(|k| k.0).collect();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::mirror::AnnotLite;
    use crate::search::model::{F_VECTOR, RootKind};
    use std::path::PathBuf;

    fn clock() -> Clock {
        Clock {
            now_ms: day(2024, 6, 15) + 12 * 3_600_000,
            tz_offset_min: 0,
        }
    }
    fn day(y: i64, m: i64, d: i64) -> i64 {
        days_from_civil(y, m, d) * DAY_MS
    }
    fn q(text: &str) -> SearchQuery {
        SearchQuery {
            text: text.into(),
            scope: Scope::Folder,
            tags: None,
            colors: None,
            formats: None,
            size: None,
            orient: None,
            rating: None,
            time: None,
            more: None,
            similar: None,
        }
    }
    fn lib() -> Index {
        Index::new(PathBuf::from("/r"), RootKind::Lib { uid: "u".into() })
    }
    fn meta(rel: &str, w: u32, h: u32) -> Rec {
        let mut r = Rec::listed(rel, 1000, 0);
        r.w = w;
        r.h = h;
        r.stage = Stage::Meta;
        r
    }
    fn names(ix: &Index, e: &Eval) -> Vec<String> {
        e.hits
            .iter()
            .map(|h| ix.recs[h.rel_idx as usize].rel.clone())
            .collect()
    }
    fn run(ix: &Index, q: &SearchQuery) -> Eval {
        eval_index(ix, &compile(q, clock()), None, &[])
    }
    fn annot(tags: &[&str]) -> AnnotLite {
        AnnotLite {
            tags: tags.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn query_json_shape_camel_case() {
        let j = r##"{"text":"猫","scope":{"kind":"lib","id":3,"dir":"a/b"},
          "tags":{"names":["角色"],"mode":"any"},
          "formats":["jpeg","heic"],
          "size":{"short":[100,null]},
          "orient":{"ratio":"16:9"},
          "rating":{"min":3},
          "time":{"field":"shot","preset":"7d"},
          "more":{"alpha":true,"domains":["a.com"],"bytes":[null,5]},
          "similar":{"probe":2,"label":"x"},
          "colors":[{"target":{"hex":"#fff"},"closeness":0.5,"minShare":0.1}]}"##;
        let v: SearchQuery = serde_json::from_str(j).unwrap();
        assert_eq!(
            v.scope,
            Scope::Lib {
                id: LibraryId(3),
                dir: Some("a/b".into())
            }
        );
        assert_eq!(
            v.time,
            Some(TimeCond::Preset {
                field: TimeField::Shot,
                preset: Preset::D7
            })
        );
        let back: serde_json::Value = serde_json::to_value(&v).unwrap();
        let orig: serde_json::Value = serde_json::from_str(j).unwrap();
        assert_eq!(back, orig);
        let r: SearchQuery = serde_json::from_str(
            r#"{"text":"","scope":{"kind":"all"},"tags":{"none":true},"rating":{"none":true},
            "time":{"field":"mtime","from":"2024-01-01","to":null},"similar":{"id":7,"label":"a"}}"#,
        )
        .unwrap();
        assert_eq!(
            r.similar,
            Some(SimilarCond::Id {
                id: FileId(7),
                label: "a".into()
            })
        );
        assert!(matches!(r.time, Some(TimeCond::Range { .. })));
        let folder: SearchQuery =
            serde_json::from_str(r#"{"text":"","scope":{"kind":"folder"}}"#).unwrap();
        assert_eq!(
            serde_json::to_string(&folder).unwrap(),
            r#"{"text":"","scope":{"kind":"folder"}}"#
        );
    }

    #[test]
    fn formats_filter() {
        let mut ix = lib();
        let mut a = meta("a.png", 10, 10);
        a.fmt = Some(Fmt::Png);
        let mut b = meta("b.jpg", 10, 10);
        b.fmt = Some(Fmt::Jpeg);
        ix.upsert(a);
        ix.upsert(b);
        let mut s = q("");
        s.formats = Some(vec![Fmt::Png]);
        assert_eq!(names(&ix, &run(&ix, &s)), ["a.png"]);
        s.formats = Some(vec![Fmt::Gif]);
        assert!(run(&ix, &s).hits.is_empty());
    }

    #[test]
    fn size_filter_uses_short_and_long_edges() {
        let mut ix = lib();
        ix.upsert(meta("a", 2000, 1000));
        ix.upsert(meta("b", 500, 400));
        ix.upsert(meta("unread", 0, 0));
        let mut s = q("");
        s.size = Some(SizeCond {
            short: Some([Some(800), None]),
            long: None,
        });
        assert_eq!(names(&ix, &run(&ix, &s)), ["a"]);
        s.size = Some(SizeCond {
            short: None,
            long: Some([None, Some(500)]),
        });
        assert_eq!(names(&ix, &run(&ix, &s)), ["b"]);
    }

    #[test]
    fn orient_boundaries() {
        let mut ix = lib();
        ix.upsert(meta("sq102", 1020, 1000));
        ix.upsert(meta("sq103", 1030, 1000));
        ix.upsert(meta("sq098", 980, 1000));
        ix.upsert(meta("sq097", 970, 1000));
        ix.upsert(meta("wide", 1600, 900));
        let mut s = q("");
        s.orient = Some(OrientCond::Shape {
            shape: Shape::Square,
        });
        assert_eq!(names(&ix, &run(&ix, &s)), ["sq102", "sq098"]);
        s.orient = Some(OrientCond::Shape {
            shape: Shape::Landscape,
        });
        assert_eq!(names(&ix, &run(&ix, &s)), ["sq103", "wide"]);
        s.orient = Some(OrientCond::Shape {
            shape: Shape::Portrait,
        });
        assert_eq!(names(&ix, &run(&ix, &s)), ["sq097"]);
        s.orient = Some(OrientCond::Ratio {
            ratio: "16:9".into(),
        });
        assert_eq!(names(&ix, &run(&ix, &s)), ["wide"]);
        s.orient = Some(OrientCond::Ratio {
            ratio: "1:1".into(),
        });
        assert_eq!(names(&ix, &run(&ix, &s)), ["sq102", "sq098"]);
    }

    #[test]
    fn rating_filter() {
        let mut ix = lib();
        for n in ["a", "b", "c"] {
            ix.upsert(meta(n, 1, 1));
        }
        ix.set_annot(
            "a",
            AnnotLite {
                rating: Some(5),
                ..Default::default()
            },
        );
        ix.set_annot(
            "b",
            AnnotLite {
                rating: Some(2),
                ..Default::default()
            },
        );
        let mut s = q("");
        s.rating = Some(RatingCond::Min { min: 3 });
        assert_eq!(names(&ix, &run(&ix, &s)), ["a"]);
        s.rating = Some(RatingCond::None { none: true });
        assert_eq!(names(&ix, &run(&ix, &s)), ["c"]);
    }

    #[test]
    fn tags_all_any_none_and_hierarchy() {
        let mut ix = lib();
        for n in ["a", "b", "c"] {
            ix.upsert(meta(n, 1, 1));
        }
        ix.set_annot("a", annot(&["角色/女性", "Ｒed"]));
        ix.set_annot("b", annot(&["角色"]));
        let mut s = q("");
        let t = |names: &[&str], mode| {
            Some(TagsCond::Names {
                names: names.iter().map(|s| s.to_string()).collect(),
                mode,
            })
        };
        s.tags = t(&["角色"], TagMode::Any);
        assert_eq!(names(&ix, &run(&ix, &s)), ["a", "b"]);
        s.tags = t(&["角色/女性"], TagMode::Any);
        assert_eq!(names(&ix, &run(&ix, &s)), ["a"]);
        s.tags = t(&["角色", "red"], TagMode::All);
        assert_eq!(names(&ix, &run(&ix, &s)), ["a"]);
        s.tags = t(&["角色", "nope"], TagMode::Any);
        assert_eq!(names(&ix, &run(&ix, &s)), ["a", "b"]);
        s.tags = t(&["角色", "nope"], TagMode::All);
        assert!(run(&ix, &s).hits.is_empty());
        s.tags = Some(TagsCond::None { none: true });
        assert_eq!(names(&ix, &run(&ix, &s)), ["c"]);
        // 前缀不带斜杠不算子标签
        ix.set_annot("c", annot(&["角色扮演"]));
        s.tags = t(&["角色"], TagMode::Any);
        assert_eq!(names(&ix, &run(&ix, &s)), ["a", "b"]);
    }

    #[test]
    fn dir_index_never_matches_annotation_conditions() {
        let mut ix = Index::new(PathBuf::from("/d"), RootKind::Dir);
        ix.upsert(meta("a", 1, 1));
        let mut s = q("");
        s.tags = Some(TagsCond::None { none: true });
        assert!(run(&ix, &s).hits.is_empty());
        s.tags = None;
        s.rating = Some(RatingCond::None { none: true });
        assert!(run(&ix, &s).hits.is_empty());
        s.rating = None;
        assert_eq!(run(&ix, &s).hits.len(), 1);
    }

    #[test]
    fn listed_counts_pending_on_meta_conditions() {
        let mut ix = lib();
        ix.upsert(Rec::listed("a", 1, 1));
        ix.upsert(meta("b", 100, 100));
        let mut s = q("");
        s.size = Some(SizeCond {
            short: Some([Some(50), None]),
            long: None,
        });
        let e = run(&ix, &s);
        assert_eq!(names(&ix, &e), ["b"]);
        assert_eq!(e.pending, 1);
        // 只有文字与标注条件时，Listed 照常判断、不计 pending
        s.size = None;
        s.text = "a".into();
        let e = run(&ix, &s);
        assert_eq!((names(&ix, &e), e.pending), (vec!["a".to_string()], 0));
        // 文字不命中的 Listed 不算 pending
        s.size = Some(SizeCond {
            short: Some([Some(50), None]),
            long: None,
        });
        s.text = "zzz".into();
        assert_eq!(run(&ix, &s).pending, 0);
    }

    #[test]
    fn more_flags_cameras_domains_bytes_source() {
        let mut ix = lib();
        let mut a = meta("a", 1, 1);
        a.flags = F_ALPHA | F_GPS;
        a.camera = 1;
        a.size = 500;
        let mut b = meta("b", 1, 1);
        b.flags = F_VECTOR;
        b.size = 5000;
        ix.upsert(a);
        ix.upsert(b);
        ix.cameras.push("Canon EOS".into());
        ix.set_annot(
            "a",
            AnnotLite {
                source_page: Some("https://www.Pixiv.net/art/1".into()),
                ..Default::default()
            },
        );
        let mut s = q("");
        let m = |f: &dyn Fn(&mut MoreCond)| {
            let mut m = MoreCond::default();
            f(&mut m);
            Some(m)
        };
        s.more = m(&|m| m.alpha = Some(true));
        assert_eq!(names(&ix, &run(&ix, &s)), ["a"]);
        s.more = m(&|m| m.gps = Some(true));
        assert_eq!(names(&ix, &run(&ix, &s)), ["a"]);
        s.more = m(&|m| m.animated = Some(true));
        assert!(run(&ix, &s).hits.is_empty());
        s.more = m(&|m| m.cameras = Some(vec!["canon eos".into()]));
        assert_eq!(names(&ix, &run(&ix, &s)), ["a"]);
        s.more = m(&|m| m.cameras = Some(vec!["Nikon".into()]));
        assert!(run(&ix, &s).hits.is_empty());
        s.more = m(&|m| m.bytes = Some([Some(1000), None]));
        assert_eq!(names(&ix, &run(&ix, &s)), ["b"]);
        s.more = m(&|m| m.source = Some(true));
        assert_eq!(names(&ix, &run(&ix, &s)), ["a"]);
        s.more = m(&|m| m.domains = Some(vec!["pixiv.net".into()]));
        assert_eq!(names(&ix, &run(&ix, &s)), ["a"]);
        s.more = m(&|m| m.domains = Some(vec!["xiv.net".into()]));
        assert!(run(&ix, &s).hits.is_empty());
        s.more = m(&|m| m.ai = Some(true));
        assert!(run(&ix, &s).hits.is_empty());
    }

    #[test]
    fn text_scores_and_excludes() {
        let mut ix = lib();
        ix.upsert(meta("cats/cat.png", 1, 1));
        ix.upsert(meta("x/dog.png", 1, 1));
        ix.upsert(meta("x/other.png", 1, 1));
        ix.set_annot(
            "x/dog.png",
            AnnotLite {
                tags: vec!["cat".into()],
                ..Default::default()
            },
        );
        ix.set_prompt("x/other.png", Some("a CAT sleeping".into()));
        let e = run(&ix, &q("CAT"));
        let got: Vec<(String, u32)> = e
            .hits
            .iter()
            .map(|h| (ix.recs[h.rel_idx as usize].rel.clone(), h.score))
            .collect();
        assert_eq!(
            got,
            [
                ("cats/cat.png".into(), 8),
                ("x/dog.png".into(), 4),
                ("x/other.png".into(), 1)
            ]
        );
        let e = run(&ix, &q("cat -dog"));
        assert_eq!(names(&ix, &e), ["cats/cat.png", "x/other.png"]);
    }

    #[test]
    fn dir_prefix_and_exclude() {
        let mut ix = lib();
        for n in ["a/1", "a/b/2", "ab/3", "c/4", "top"] {
            ix.upsert(meta(n, 1, 1));
        }
        let c = compile(&q(""), clock());
        let e = eval_index(&ix, &c, Some("a"), &[]);
        assert_eq!(names(&ix, &e), ["a/1", "a/b/2"]);
        let e = eval_index(&ix, &c, None, &["a/b".to_string(), "c".to_string()]);
        assert_eq!(names(&ix, &e), ["a/1", "ab/3", "top"]);
        let e = eval_index(&ix, &c, Some("a"), &["a/b".to_string()]);
        assert_eq!(names(&ix, &e), ["a/1"]);
    }

    fn time_hits(tz: i32, field: TimeField, vals: &[(&str, i64)], t: TimeCond) -> Vec<String> {
        let mut ix = lib();
        for (n, v) in vals {
            let mut r = meta(n, 1, 1);
            match field {
                TimeField::Mtime => r.mtime_ms = *v,
                TimeField::Shot => r.shot_ms = Some(*v),
                TimeField::Collected => {
                    ix.set_annot(
                        n,
                        AnnotLite {
                            collected_ms: Some(*v),
                            ..Default::default()
                        },
                    );
                }
            }
            ix.upsert(r);
        }
        let mut s = q("");
        s.time = Some(t);
        let c = compile(
            &s,
            Clock {
                tz_offset_min: tz,
                ..clock()
            },
        );
        names(&ix, &eval_index(&ix, &c, None, &[]))
    }

    #[test]
    fn today_preset_respects_time_zone() {
        let h = 3_600_000;
        let t = |f| TimeCond::Preset {
            field: f,
            preset: Preset::Today,
        };
        // now = 2024-06-15 12:00 UTC。+480：本地 20:00，今天从 6/14 16:00 UTC 起。
        let epoch_start = day(2024, 6, 14) + 16 * h;
        for f in [TimeField::Mtime, TimeField::Collected] {
            let got = time_hits(
                480,
                f,
                &[("in", epoch_start), ("out", epoch_start - 1)],
                t(f),
            );
            assert_eq!(got, ["in"], "{f:?}");
        }
        // −300：本地 07:00，今天从 6/15 05:00 UTC 起。
        let epoch_start = day(2024, 6, 15) + 5 * h;
        for f in [TimeField::Mtime, TimeField::Collected] {
            let got = time_hits(
                -300,
                f,
                &[("in", epoch_start), ("out", epoch_start - 1)],
                t(f),
            );
            assert_eq!(got, ["in"], "{f:?}");
        }
        // 拍摄时间是墙上毫秒，与时区无关：当天 00:00 起。
        let wall = day(2024, 6, 15);
        for tz in [480, -300] {
            let got = time_hits(
                tz,
                TimeField::Shot,
                &[("in", wall), ("out", wall - 1)],
                t(TimeField::Shot),
            );
            assert_eq!(got, ["in"], "tz {tz}");
        }
    }

    #[test]
    fn seven_day_preset_and_custom_dates() {
        let wall = day(2024, 6, 9);
        let t = TimeCond::Preset {
            field: TimeField::Shot,
            preset: Preset::D7,
        };
        assert_eq!(
            time_hits(0, TimeField::Shot, &[("in", wall), ("out", wall - 1)], t),
            ["in"]
        );
        // 自定义日期：to 含当天整天；本地日期换成纪元要减时区偏移。
        let range = |from: Option<&str>, to: Option<&str>| TimeCond::Range {
            field: TimeField::Mtime,
            from: from.map(String::from),
            to: to.map(String::from),
        };
        let h = 3_600_000;
        let start = day(2024, 6, 1) - 8 * h; // +480 的 6/1 本地零点
        let end = day(2024, 6, 3) - 8 * h; // 6/2 结束
        let got = time_hits(
            480,
            TimeField::Mtime,
            &[
                ("lo", start),
                ("hi", end - 1),
                ("before", start - 1),
                ("after", end),
            ],
            range(Some("2024-06-01"), Some("2024-06-02")),
        );
        assert_eq!(got, ["lo", "hi"]);
        let got = time_hits(
            0,
            TimeField::Mtime,
            &[("a", 5), ("b", day(2024, 6, 1))],
            range(None, Some("2024-01-01")),
        );
        assert_eq!(got, ["a"]);
        assert!(parse_date("2023-02-29").is_none());
        assert!(parse_date("2024-02-29").is_some());
    }

    #[test]
    fn missing_shot_time_does_not_match() {
        let t = TimeCond::Preset {
            field: TimeField::Shot,
            preset: Preset::D30,
        };
        let mut ix = lib();
        ix.upsert(meta("a", 1, 1));
        let mut s = q("");
        s.time = Some(t);
        assert!(run(&ix, &s).hits.is_empty());
    }

    #[test]
    fn unreadable_records_still_match_metadata_conditions() {
        let mut ix = lib();
        let mut a = meta("a", 2000, 1000);
        a.stage = Stage::Unreadable;
        a.fmt = Some(Fmt::Heic);
        ix.upsert(a);
        let mut s = q("");
        s.size = Some(SizeCond {
            short: Some([Some(800), None]),
            long: None,
        });
        let e = run(&ix, &s);
        assert_eq!((names(&ix, &e), e.pending), (vec!["a".to_string()], 0));
        s.size = None;
        s.formats = Some(vec![Fmt::Heic]);
        assert_eq!(names(&ix, &run(&ix, &s)), ["a"]);
        s.formats = Some(vec![Fmt::Png]);
        assert!(run(&ix, &s).hits.is_empty());
    }

    #[test]
    fn none_false_means_no_condition() {
        let mut ix = lib();
        ix.upsert(meta("a", 1, 1));
        ix.upsert(meta("b", 1, 1));
        ix.set_annot("a", annot(&["x"]));
        let mut s = q("");
        s.tags = Some(TagsCond::None { none: false });
        s.rating = Some(RatingCond::None { none: false });
        assert_eq!(run(&ix, &s).hits.len(), 2);
    }

    #[test]
    fn listed_with_mtime_or_bytes_condition_is_not_pending() {
        let mut ix = lib();
        ix.upsert(Rec::listed("a", 5000, 100));
        ix.upsert(Rec::listed("b", 10, 100));
        let mut s = q("");
        s.more = Some(MoreCond {
            bytes: Some([Some(1000), None]),
            ..Default::default()
        });
        let e = run(&ix, &s);
        assert_eq!((names(&ix, &e), e.pending), (vec!["a".to_string()], 0));
        s.more = None;
        s.time = Some(TimeCond::Range {
            field: TimeField::Mtime,
            from: None,
            to: Some("1970-01-01".into()),
        });
        let e = run(&ix, &s);
        assert_eq!((e.hits.len(), e.pending), (2, 0));
    }

    #[test]
    fn dir_index_collected_time_never_matches() {
        let mut ix = Index::new(PathBuf::from("/d"), RootKind::Dir);
        ix.upsert(meta("a", 1, 1));
        let mut s = q("");
        s.time = Some(TimeCond::Preset {
            field: TimeField::Collected,
            preset: Preset::D30,
        });
        assert!(run(&ix, &s).hits.is_empty());
    }

    #[test]
    fn set_annot_and_prompt_update_matching() {
        let mut ix = lib();
        ix.upsert(meta("d/a.png", 1, 1));
        assert!(run(&ix, &q("猫")).hits.is_empty());
        ix.set_annot("d/a.png", annot(&["ＣＡＴ猫"]));
        assert_eq!(run(&ix, &q("cat")).hits[0].score, 4);
        ix.set_annot("d/a.png", annot(&[]));
        assert!(run(&ix, &q("cat")).hits.is_empty());
        ix.set_prompt("d/a.png", Some("Sleeping CAT".into()));
        assert_eq!(run(&ix, &q("cat")).hits[0].score, 1);
        ix.set_prompt("d/a.png", None);
        assert!(run(&ix, &q("cat")).hits.is_empty());
        assert_eq!(run(&ix, &q("D")).hits[0].score, 3);
        // 先有标注后有记录
        ix.set_annot("late.png", annot(&["zz"]));
        ix.upsert(meta("late.png", 1, 1));
        assert_eq!(run(&ix, &q("zz")).hits.len(), 1);
    }

    fn feat(rel: &str, w: u32, h: u32, cols: &[([u8; 3], f32)], hash: Option<(u64, u64)>) -> Rec {
        let mut r = meta(rel, w, h);
        r.stage = Stage::Featured;
        r.colors = cols
            .iter()
            .map(|&(rgb, sh)| {
                (
                    gi::pack_lab(gi::srgb_to_oklab(rgb)),
                    (sh * 255.0).round() as u8,
                )
            })
            .collect();
        r.hash = hash;
        r
    }
    fn color_q(hex: &str, minshare: f64) -> ColorCond {
        ColorCond {
            target: ColorTarget::Hex { hex: hex.into() },
            closeness: 0.5,
            min_share: minshare,
        }
    }
    const ROSE: [u8; 3] = [230, 30, 100];
    const GRAY: [u8; 3] = [128, 128, 128];
    const BLUE: [u8; 3] = [20, 60, 200];

    #[test]
    fn color_share_threshold_and_all_conditions() {
        let mut ix = lib();
        ix.upsert(feat("rose.png", 10, 10, &[(ROSE, 0.4), (GRAY, 0.6)], None));
        ix.upsert(feat("dot.png", 10, 10, &[(GRAY, 0.97), (ROSE, 0.03)], None));
        ix.upsert(feat(
            "both.png",
            10,
            10,
            &[(ROSE, 0.4), (BLUE, 0.4), (GRAY, 0.2)],
            None,
        ));
        let mut qq = q("");
        qq.colors = Some(vec![color_q("#e61e64", 0.10)]);
        let e = run(&ix, &qq);
        assert_eq!(names(&ix, &e), ["rose.png", "both.png"]);
        assert_eq!(e.pending, 0);
        qq.colors = Some(vec![color_q("#e61e64", 0.10), color_q("#143cc8", 0.10)]);
        assert_eq!(names(&ix, &run(&ix, &qq)), ["both.png"]);
        qq.colors = Some(vec![
            color_q("#e61e64", 0.10),
            color_q("#143cc8", 0.10),
            color_q("#808080", 0.5),
        ]);
        assert!(run(&ix, &qq).hits.is_empty());
    }

    #[test]
    fn camel_case_presets_and_strict_hex() {
        for (name, ok) in [("lowSat", true), ("vivid", true), ("low_sat", false)] {
            let j = format!(
                r#"{{"text":"","scope":{{"kind":"all"}},"colors":[{{"target":{{"preset":"{name}"}},"closeness":0.5,"minShare":0.1}}]}}"#
            );
            let v: SearchQuery = serde_json::from_str(&j).unwrap();
            let Some(cs) = v.colors else { panic!() };
            assert_eq!(color_gate(&cs[0]).target.is_some(), ok, "{name}");
        }
        assert_eq!(parse_hex("#+1+2+3"), None);
        assert_eq!(parse_hex("#+12345"), None);
        assert_eq!(parse_hex("#e61E64"), Some([230, 30, 100]));
        assert_eq!(parse_hex("fff"), Some([255, 255, 255]));
    }

    #[test]
    fn preset_and_bad_targets() {
        let mut ix = lib();
        ix.upsert(feat("rose.png", 10, 10, &[(ROSE, 0.4), (GRAY, 0.6)], None));
        ix.upsert(feat("gray.png", 10, 10, &[(GRAY, 1.0)], None));
        let mut qq = q("");
        qq.colors = Some(vec![ColorCond {
            target: ColorTarget::Preset {
                preset: "rose".into(),
            },
            closeness: 0.5,
            min_share: 0.1,
        }]);
        assert_eq!(names(&ix, &run(&ix, &qq)), ["rose.png"]);
        for bad in [
            ColorTarget::Preset {
                preset: "nope".into(),
            },
            ColorTarget::Hex { hex: "#12".into() },
        ] {
            qq.colors = Some(vec![ColorCond {
                target: bad,
                closeness: 0.5,
                min_share: 0.1,
            }]);
            assert!(run(&ix, &qq).hits.is_empty());
        }
    }

    #[test]
    fn color_pending_for_unbuilt_records() {
        let mut ix = lib();
        ix.upsert(Rec::listed("l.png", 1, 0));
        ix.upsert(meta("m.png", 10, 10));
        let mut u = meta("u.png", 10, 10);
        u.stage = Stage::Unreadable;
        ix.upsert(u);
        ix.upsert(feat("f.png", 10, 10, &[(ROSE, 0.5)], None));
        let mut qq = q("");
        qq.colors = Some(vec![color_q("#e61e64", 0.1)]);
        let e = run(&ix, &qq);
        assert_eq!(names(&ix, &e), ["f.png"]);
        assert_eq!(e.pending, 3);
        // 元数据条件先挡掉的不计 pending。
        qq.size = Some(SizeCond {
            short: Some([Some(100), None]),
            long: None,
        });
        let e = run(&ix, &qq);
        assert!(e.hits.is_empty());
        assert_eq!(e.pending, 1);
    }

    fn target(hash: (u64, u64), aspect: f32, ex: Option<&str>) -> SimilarTarget {
        SimilarTarget {
            hash,
            aspect,
            palette: gi::Palette {
                swatches: vec![gi::Swatch {
                    lab: gi::srgb_to_oklab(ROSE),
                    share: 1.0,
                }],
                alpha_share: 0.0,
            },
            exclude: ex.map(|r| (PathBuf::from("/r"), r.to_string())),
        }
    }
    fn sim_q() -> SearchQuery {
        let mut qq = q("");
        qq.similar = Some(SimilarCond::Id {
            id: FileId(1),
            label: "x".into(),
        });
        qq
    }
    fn run_sim(ix: &Index, t: SimilarTarget) -> (Eval, Vec<Hit>) {
        let c = compile_with(&sim_q(), clock(), Some(t));
        let mut e = eval_index(ix, &c, None, &[]);
        rank(ix, &c, &mut e.hits);
        let h = e.hits.clone();
        (e, h)
    }

    #[test]
    fn similar_exclusion_is_per_index() {
        let mk = |root: &str| {
            let mut ix = Index::new(PathBuf::from(root), RootKind::Lib { uid: root.into() });
            ix.upsert(feat("same.png", 10, 10, &[(ROSE, 1.0)], Some((0, 0))));
            ix
        };
        let (a, b) = (mk("/r"), mk("/s"));
        let c = compile_with(
            &sim_q(),
            clock(),
            Some(target((0, 0), 1.0, Some("same.png"))),
        );
        assert!(eval_index(&a, &c, None, &[]).hits.is_empty());
        assert_eq!(eval_index(&b, &c, None, &[]).hits.len(), 1);
    }

    #[test]
    fn similar_sorted_by_distance_and_capped_at_max() {
        let mut ix = lib();
        let flip = |n: u32| (1u64 << n) - 1; // 与 0 相距 n 位
        ix.upsert(feat("self.png", 10, 10, &[(ROSE, 1.0)], Some((0, 0))));
        ix.upsert(feat(
            "d5.png",
            10,
            10,
            &[(ROSE, 1.0)],
            Some((flip(5), flip(5))),
        ));
        ix.upsert(feat(
            "d2.png",
            10,
            10,
            &[(ROSE, 1.0)],
            Some((flip(2), flip(2))),
        ));
        ix.upsert(feat(
            "d22.png",
            10,
            10,
            &[(ROSE, 1.0)],
            Some((flip(22), flip(22))),
        ));
        ix.upsert(feat(
            "d23.png",
            10,
            10,
            &[(ROSE, 1.0)],
            Some((flip(23), flip(23))),
        ));
        ix.upsert(feat("flat.png", 10, 10, &[(ROSE, 1.0)], None));
        let (e, hits) = run_sim(&ix, target((0, 0), 1.0, Some("self.png")));
        let rels: Vec<_> = hits
            .iter()
            .map(|h| ix.recs[h.rel_idx as usize].rel.as_str())
            .collect();
        assert_eq!(rels, ["d2.png", "d5.png", "d22.png"]);
        assert_eq!(hits[0].score, 998);
        assert_eq!(hits[2].score, 978);
        assert_eq!(e.pending, 0);
    }

    #[test]
    fn similar_ties_break_by_aspect_then_palette_and_limit() {
        let mut ix = lib();
        ix.upsert(feat("wide.png", 20, 10, &[(ROSE, 1.0)], Some((0, 0))));
        ix.upsert(feat("sq_gray.png", 10, 10, &[(GRAY, 1.0)], Some((0, 0))));
        ix.upsert(feat("sq_rose.png", 10, 10, &[(ROSE, 1.0)], Some((0, 0))));
        let (_, hits) = run_sim(&ix, target((0, 0), 1.0, None));
        let rels: Vec<_> = hits
            .iter()
            .map(|h| ix.recs[h.rel_idx as usize].rel.as_str())
            .collect();
        assert_eq!(rels, ["sq_rose.png", "sq_gray.png", "wide.png"]);
        let mut big = lib();
        for i in 0..(SIMILAR_LIMIT + 20) {
            big.upsert(feat(
                &format!("{i}.png"),
                10,
                10,
                &[(ROSE, 1.0)],
                Some((0, 0)),
            ));
        }
        let (_, hits) = run_sim(&big, target((0, 0), 1.0, None));
        assert_eq!(hits.len(), SIMILAR_LIMIT);
    }

    #[test]
    fn similar_pending_for_unbuilt_but_not_flat() {
        let mut ix = lib();
        ix.upsert(Rec::listed("l.png", 1, 0));
        ix.upsert(meta("m.png", 10, 10));
        let mut u = meta("u.png", 10, 10);
        u.stage = Stage::Unreadable;
        ix.upsert(u);
        ix.upsert(feat("flat.png", 10, 10, &[(ROSE, 1.0)], None));
        let (e, hits) = run_sim(&ix, target((0, 0), 1.0, None));
        assert!(hits.is_empty());
        assert_eq!(e.pending, 3);
    }

    #[test]
    fn similar_combines_with_color_condition() {
        let mut ix = lib();
        ix.upsert(feat("a.png", 10, 10, &[(ROSE, 1.0)], Some((0, 0))));
        ix.upsert(feat("b.png", 10, 10, &[(GRAY, 1.0)], Some((0, 0))));
        let mut qq = sim_q();
        qq.colors = Some(vec![color_q("#e61e64", 0.1)]);
        let c = compile_with(&qq, clock(), Some(target((0, 0), 1.0, None)));
        assert_eq!(names(&ix, &eval_index(&ix, &c, None, &[])), ["a.png"]);
    }

    #[test]
    fn rank_text_score_desc_then_natural_name() {
        let mut ix = lib();
        for n in ["img10.png", "img2.png", "Img1.png", "z.png"] {
            ix.upsert(meta(n, 1, 1));
        }
        let c = compile(&q(""), clock());
        let mut hits: Vec<Hit> = (0..4)
            .map(|i| Hit {
                rel_idx: i,
                score: if i == 3 { 5 } else { 1 },
            })
            .collect();
        rank(&ix, &c, &mut hits);
        let rels: Vec<_> = hits
            .iter()
            .map(|h| ix.recs[h.rel_idx as usize].rel.as_str())
            .collect();
        assert_eq!(rels, ["z.png", "Img1.png", "img2.png", "img10.png"]);
    }
}
