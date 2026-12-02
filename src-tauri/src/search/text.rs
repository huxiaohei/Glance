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

/// 待匹配的文字，各项都已 `fold`。拼音两项由后续任务填入。
pub struct Haystack<'a> {
    pub name: &'a str,
    pub dir: &'a str,
    pub tags: &'a [String],
    pub note_source: &'a [&'a str],
    pub prompt: &'a str,
    pub pinyin_name: &'a [String],
    pub pinyin_tags: &'a [String],
}

fn best_weight(term: &str, h: &Haystack) -> Option<u32> {
    let mut best: Option<u32> = None;
    let mut hit = |f: Field| best = Some(best.map_or(f.weight(), |b| b.max(f.weight())));
    if h.name.contains(term) || h.pinyin_name.iter().any(|p| p.contains(term)) {
        hit(Field::Name);
    }
    if h.tags.iter().any(|t| t.contains(term)) || h.pinyin_tags.iter().any(|p| p.contains(term)) {
        hit(Field::Tag);
    }
    if h.dir.contains(term) {
        hit(Field::Dir);
    }
    if h.note_source.iter().any(|t| t.contains(term)) {
        hit(Field::NoteSource);
    }
    if h.prompt.contains(term) {
        hit(Field::Prompt);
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
            pinyin_tags: &[],
        }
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
            pinyin_tags: &[],
        };
        assert_eq!(score(&parse("ronin"), &h), Some(3));
        assert_eq!(score(&parse("memo"), &h), Some(2));
    }
}
