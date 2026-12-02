//! 文字规范化、分词与相关度。

/// 全角折成半角、再转小写（`tag_key` 与搜索共用）。
pub fn fold(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{3000}' => ' ',
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            _ => c,
        })
        .collect::<String>()
        .to_lowercase()
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Terms {
    pub must: Vec<String>,
    pub not: Vec<String>,
}

/// 按空白分词；`-词` 进 `not`，单独的 `-` 忽略；都经 `fold`。
pub fn parse(text: &str) -> Terms {
    let mut terms = Terms::default();
    for w in fold(text).split_whitespace() {
        match w.strip_prefix('-') {
            Some("") => {}
            Some(rest) => terms.not.push(rest.to_string()),
            None => terms.must.push(w.to_string()),
        }
    }
    terms
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Name,
    Tag,
    Dir,
    NoteSource,
    Prompt,
}

impl Field {
    pub fn weight(self) -> u32 {
        match self {
            Field::Name => 8,
            Field::Tag => 4,
            Field::Dir => 3,
            Field::NoteSource => 2,
            Field::Prompt => 1,
        }
    }
}

/// 待匹配的文字，各项都已 `fold`。拼音三项是对应字段的拼音变体（不含汉字则为空）。
pub struct Haystack<'a> {
    pub name: &'a str,
    pub dir: &'a str,
    pub tags: &'a [String],
    pub note_source: &'a [&'a str],
    pub prompt: &'a str,
    pub pinyin_name: &'a [String],
    pub pinyin_dir: &'a [String],
    pub pinyin_tags: &'a [String],
}

/// 拼音命中的权重：所在字段的一半，向下取整，最少 1。
fn half(f: Field) -> u32 {
    (f.weight() / 2).max(1)
}

fn best_weight(term: &str, h: &Haystack) -> Option<u32> {
    let mut best: Option<u32> = None;
    let mut hit = |w: u32| best = Some(best.map_or(w, |b| b.max(w)));
    // 纯 ASCII 字母且至少两个才走拼音，免得单个字母满屏命中。
    let py = term.len() >= 2 && term.bytes().all(|b| b.is_ascii_alphabetic());
    let py_hit = |list: &[String]| py && list.iter().any(|p| p.contains(term));
    if h.name.contains(term) {
        hit(Field::Name.weight());
    } else if py_hit(h.pinyin_name) {
        hit(half(Field::Name));
    }
    if h.tags.iter().any(|t| t.contains(term)) {
        hit(Field::Tag.weight());
    } else if py_hit(h.pinyin_tags) {
        hit(half(Field::Tag));
    }
    if h.dir.contains(term) {
        hit(Field::Dir.weight());
    } else if py_hit(h.pinyin_dir) {
        hit(half(Field::Dir));
    }
    if h.note_source.iter().any(|t| t.contains(term)) {
        hit(Field::NoteSource.weight());
    }
    if h.prompt.contains(term) {
        hit(Field::Prompt.weight());
    }
    best
}

fn any_hit(term: &str, h: &Haystack) -> bool {
    best_weight(term, h).is_some()
}

/// 任一排除词命中或任一必含词未命中为 `None`；否则各词最高权重之和。
pub fn score(terms: &Terms, h: &Haystack) -> Option<u32> {
    if terms.not.iter().any(|t| any_hit(t, h)) {
        return None;
    }
    let mut sum = 0;
    for t in &terms.must {
        sum += best_weight(t, h)?;
    }
    Some(sum)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    fn hay<'a>(name: &'a str, tags: &'a [String], prompt: &'a str) -> Haystack<'a> {
        Haystack {
            name,
            dir: "",
            tags,
            note_source: &[],
            prompt,
            pinyin_name: &[],
            pinyin_dir: &[],
            pinyin_tags: &[],
        }
    }

    #[test]
    fn pinyin_half_weight() {
        let py = super::super::pinyin::variants("角色设计");
        let tags = s(&["角色设计"]);
        let h = Haystack {
            name: "",
            dir: "",
            tags: &tags,
            note_source: &[],
            prompt: "",
            pinyin_name: &[],
            pinyin_dir: &[],
            pinyin_tags: &py,
        };
        assert_eq!(score(&parse("jssj"), &h), Some(2));
        assert_eq!(score(&parse("juesesheji"), &h), Some(2));
        // 单字母不走拼音
        assert_eq!(score(&parse("j"), &h), None);
        // 含数字不走拼音
        assert_eq!(score(&parse("js1"), &h), None);
        // 名字的拼音是 4，目录的拼音至少 1
        let hn = Haystack {
            pinyin_name: &py,
            pinyin_tags: &[],
            ..h
        };
        assert_eq!(score(&parse("jssj"), &hn), Some(4));
        let hd = Haystack {
            pinyin_dir: &py,
            pinyin_name: &[],
            ..hn
        };
        assert_eq!(score(&parse("jssj"), &hd), Some(1));
    }

    #[test]
    fn fold_width_and_case() {
        assert_eq!(fold("ＲＯＮＩＮ"), "ronin");
        assert_eq!(fold("Ａ　Ｂ"), "a b");
    }

    #[test]
    fn parse_splits_and_negates() {
        let t = parse("赛博  -草图 ronin");
        assert_eq!(t.must, s(&["赛博", "ronin"]));
        assert_eq!(t.not, s(&["草图"]));
        let t = parse("- Ａ");
        assert_eq!(t.must, s(&["a"]));
        assert!(t.not.is_empty());
    }

    #[test]
    fn weights() {
        let none: Vec<String> = vec![];
        let tags = s(&["ronin"]);
        let t = parse("ronin");
        assert_eq!(score(&t, &hay("ronin.png", &none, "")), Some(8));
        assert_eq!(score(&t, &hay("x.png", &tags, "")), Some(4));
        assert_eq!(score(&t, &hay("x.png", &none, "a ronin")), Some(1));
        assert_eq!(Field::Dir.weight(), 3);
        assert_eq!(Field::NoteSource.weight(), 2);
    }

    #[test]
    fn terms_sum_and_exclusion() {
        let tags = s(&["cyber"]);
        let t = parse("ronin cyber");
        assert_eq!(score(&t, &hay("ronin.png", &tags, "")), Some(12));
        assert_eq!(score(&t, &hay("ronin.png", &[], "")), None);
        let t = parse("ronin -草图");
        assert_eq!(score(&t, &hay("ronin.png", &[], "草图")), None);
        assert_eq!(score(&t, &hay("ronin.png", &[], "")), Some(8));
    }

    #[test]
    fn empty_is_zero() {
        assert_eq!(score(&parse("  "), &hay("a", &[], "")), Some(0));
    }

    #[test]
    fn dir_and_note_fields() {
        let ns = ["memo ronin"];
        let h = Haystack {
            name: "a",
            dir: "ronin/x",
            tags: &[],
            note_source: &ns,
            prompt: "",
            pinyin_name: &[],
            pinyin_dir: &[],
            pinyin_tags: &[],
        };
        assert_eq!(score(&parse("ronin"), &h), Some(3));
        assert_eq!(score(&parse("memo"), &h), Some(2));
    }
}
