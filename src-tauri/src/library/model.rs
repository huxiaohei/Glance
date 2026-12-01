//! 素材库标注的数据模型与标签规则（纯数据，不碰磁盘）。

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct LibraryId(pub u32);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub page: String,
    pub title: String,
    pub image: String,
    pub collected_ms: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fingerprint {
    pub size: u64,
    pub mtime_ms: i64,
    pub b3: [u8; 16],
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FpWire {
    size: u64,
    mtime_ms: i64,
    b3: String,
}

impl Serialize for Fingerprint {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        FpWire {
            size: self.size,
            mtime_ms: self.mtime_ms,
            b3: hex16(&self.b3),
        }
        .serialize(s)
    }
}

impl<'de> Deserialize<'de> for Fingerprint {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let w = FpWire::deserialize(d)?;
        let b3 = parse_hex16(&w.b3)
            .ok_or_else(|| D::Error::custom("b3 必须是 32 个小写十六进制字符"))?;
        Ok(Fingerprint {
            size: w.size,
            mtime_ms: w.mtime_ms,
            b3,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub t: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fp: Option<Fingerprint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gone: Option<i64>,
}

pub type Items = std::collections::BTreeMap<String, Record>;

pub const MAX_TAG_CHARS: usize = 64;
pub const MAX_TAGS: usize = 50;
pub const MAX_NOTE_CHARS: usize = 2000;
pub const RETENTION_MS: i64 = 30 * 86_400_000;

impl Record {
    pub fn has_content(&self) -> bool {
        !self.tags.is_empty()
            || self.rating.is_some()
            || self.note.is_some()
            || self.source.is_some()
    }
    pub fn is_live(&self) -> bool {
        self.has_content() && self.gone.is_none()
    }
    pub fn is_clear(&self) -> bool {
        !self.has_content() && self.gone.is_none()
    }
}

/// 去首尾空白、按 `/` 切段、每段去空白、丢空段再连起来；空或超长返回 `None`。
pub fn normalize_tag(raw: &str) -> Option<String> {
    let joined = raw
        .split('/')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("/");
    let n = joined.chars().count();
    (n > 0 && n <= MAX_TAG_CHARS).then_some(joined)
}

/// 比较键：全角折成半角、再转小写。
pub fn tag_key(tag: &str) -> String {
    tag.chars()
        .map(|c| match c {
            '\u{3000}' => ' ',
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            _ => c,
        })
        .collect::<String>()
        .to_lowercase()
}

pub fn is_under(tag_key: &str, parent_key: &str) -> bool {
    tag_key == parent_key
        || tag_key
            .strip_prefix(parent_key)
            .is_some_and(|rest| rest.starts_with('/'))
}

pub fn add_tags(rec: &mut Record, add: &[String]) -> bool {
    let mut changed = false;
    for t in add {
        if rec.tags.len() >= MAX_TAGS {
            break;
        }
        let k = tag_key(t);
        if rec.tags.iter().any(|e| tag_key(e) == k) {
            continue;
        }
        rec.tags.push(t.clone());
        changed = true;
    }
    changed
}

pub fn remove_tags(rec: &mut Record, remove_keys: &[String]) -> bool {
    let before = rec.tags.len();
    rec.tags.retain(|t| !remove_keys.contains(&tag_key(t)));
    rec.tags.len() != before
}

pub fn hex16(b: &[u8; 16]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn parse_hex16(s: &str) -> Option<[u8; 16]> {
    let s = s.as_bytes();
    if s.len() != 32 {
        return None;
    }
    let val = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let mut out = [0u8; 16];
    for (i, o) in out.iter_mut().enumerate() {
        *o = val(s[2 * i])? << 4 | val(s[2 * i + 1])?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_trims_and_collapses_slashes() {
        assert_eq!(
            normalize_tag("  角色 / 女性//立绘/ "),
            Some("角色/女性/立绘".into())
        );
        assert_eq!(normalize_tag(" / "), None);
        assert_eq!(normalize_tag(&"字".repeat(65)), None);
        assert_eq!(
            normalize_tag(&"字".repeat(64)).map(|s| s.chars().count()),
            Some(64)
        );
    }
    #[test]
    fn tag_key_folds_case_and_fullwidth() {
        assert_eq!(tag_key("ＵＩ　Kit"), tag_key("ui kit"));
        assert_ne!(tag_key("角色"), tag_key("角色/女性"));
    }
    #[test]
    fn add_tags_dedups_by_key_and_keeps_first_spelling() {
        let mut r = Record::default();
        assert!(add_tags(&mut r, &["UI".into(), "ui".into(), "场景".into()]));
        assert_eq!(r.tags, vec!["UI", "场景"]);
        assert!(!add_tags(&mut r, &["Ui".into()]));
    }
    #[test]
    fn add_tags_caps_at_fifty() {
        let mut r = Record::default();
        let fifty: Vec<String> = (0..50).map(|i| format!("t{i}")).collect();
        assert!(add_tags(&mut r, &fifty));
        assert_eq!(r.tags.len(), 50);
        assert!(!add_tags(&mut r, &["extra".into()]));
        assert_eq!(r.tags.len(), 50);
    }
    #[test]
    fn remove_tags_matches_keys_exactly() {
        let mut r = Record {
            tags: vec!["UI".into(), "UI/图标".into()],
            ..Default::default()
        };
        assert!(remove_tags(&mut r, &[tag_key("ui")]));
        assert_eq!(r.tags, vec!["UI/图标"]);
        assert!(!remove_tags(&mut r, &[tag_key("ui")]));
    }
    #[test]
    fn is_under_matches_children_only() {
        assert!(is_under("角色/女性", "角色"));
        assert!(is_under("角色", "角色"));
        assert!(!is_under("角色设计", "角色"));
    }
    #[test]
    fn record_json_omits_empty_fields_in_fixed_order() {
        let r = Record {
            t: 5,
            tags: vec!["a".into()],
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_string(&r).unwrap(),
            r#"{"t":5,"tags":["a"]}"#
        );
    }
    #[test]
    fn record_json_full_order_and_roundtrip() {
        let r = Record {
            t: 1,
            tags: vec!["a".into()],
            rating: Some(3),
            note: Some("n".into()),
            source: Some(Source {
                page: "p".into(),
                title: "t".into(),
                image: "i".into(),
                collected_ms: 9,
            }),
            fp: Some(Fingerprint {
                size: 2,
                mtime_ms: 3,
                b3: [0x01; 16],
            }),
            gone: Some(7),
        };
        let s = serde_json::to_string(&r).unwrap();
        let order: Vec<usize> = [
            "\"t\"",
            "\"tags\"",
            "\"rating\"",
            "\"note\"",
            "\"source\"",
            "\"fp\"",
            "\"gone\"",
        ]
        .iter()
        .map(|k| s.find(k).unwrap())
        .collect();
        assert!(order.windows(2).all(|w| w[0] < w[1]));
        assert!(s.contains("\"collectedMs\":9"));
        assert_eq!(serde_json::from_str::<Record>(&s).unwrap(), r);
    }
    #[test]
    fn fingerprint_roundtrips_as_hex() {
        let fp = Fingerprint {
            size: 10,
            mtime_ms: -3,
            b3: [0xab; 16],
        };
        let s = serde_json::to_string(&fp).unwrap();
        assert_eq!(
            s,
            format!(r#"{{"size":10,"mtimeMs":-3,"b3":"{}"}}"#, "ab".repeat(16))
        );
        assert_eq!(serde_json::from_str::<Fingerprint>(&s).unwrap(), fp);
        let bad = r#"{"size":1,"mtimeMs":1,"b3":"zz"}"#;
        assert!(serde_json::from_str::<Fingerprint>(bad).is_err());
        let upper = format!(r#"{{"size":1,"mtimeMs":1,"b3":"{}"}}"#, "AB".repeat(16));
        assert!(serde_json::from_str::<Fingerprint>(&upper).is_err());
    }
    #[test]
    fn live_clear_and_gone_states() {
        let empty = Record::default();
        assert!(!empty.has_content() && !empty.is_live() && empty.is_clear());
        let live = Record {
            rating: Some(5),
            ..Default::default()
        };
        assert!(live.has_content() && live.is_live() && !live.is_clear());
        let gone = Record {
            rating: Some(5),
            gone: Some(1),
            ..Default::default()
        };
        assert!(gone.has_content() && !gone.is_live() && !gone.is_clear());
        let cleared_gone = Record {
            gone: Some(1),
            ..Default::default()
        };
        assert!(!cleared_gone.is_live() && !cleared_gone.is_clear());
    }
    #[test]
    fn hex_helpers() {
        assert_eq!(parse_hex16(&hex16(&[0x0f; 16])), Some([0x0f; 16]));
        assert_eq!(parse_hex16("abc"), None);
    }
}
