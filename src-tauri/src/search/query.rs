//! 查询条件模型与求值（属性、标注、文字；颜色与相似在后续任务）。

use super::model::{F_AI, F_ALPHA, F_ANIMATED, F_GPS, Fmt, Folded, Index, Rec, RootKind, Stage};
use super::text::{Haystack, Terms, fold, parse, score};
use crate::catalog::registry::FileId;
use crate::library::model::LibraryId;
use serde::{Deserialize, Serialize};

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

pub struct Compiled {
    q: SearchQuery,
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

pub fn compile(q: &SearchQuery, clock: Clock) -> Compiled {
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

fn under(rel: &str, prefix: &str) -> bool {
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
            pinyin_name: &[],
            pinyin_tags: &[],
        },
    )
}

pub fn eval_index(ix: &Index, c: &Compiled, dir_prefix: Option<&str>, exclude: &[String]) -> Eval {
    let mut out = Eval::default();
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
    for (i, rec) in ix.recs.iter().enumerate() {
        if dir_prefix.is_some_and(|p| !under(&rec.rel, p)) {
            continue;
        }
        if exclude.iter().any(|p| under(&rec.rel, p)) {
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
        if c.needs_meta {
            // 读不出特征的图元数据照常判；颜色与相似条件由后续任务处理。
            if rec.stage == Stage::Listed {
                out.pending += 1;
                continue;
            }
            if cam_cond && cam_ids.is_empty() {
                continue;
            }
            if !meta_ok(c, ix, rec, &cam_ids) {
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
}
