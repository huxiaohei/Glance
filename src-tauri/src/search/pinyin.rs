//! 汉字的拼音变体：首字母串与全拼串，供文字搜索按拼音匹配。

use super::text::fold;
use pinyin::ToPinyinMulti;

/// 一个字符串至多返回的变体数（多音字组合会爆炸，截住）。
pub const MAX_VARIANTS: usize = 16;

/// 含汉字时返回首字母串与全拼串（均为小写），否则返回空。
/// 多音字按组合展开，总数至多 [`MAX_VARIANTS`]；非汉字字符 `fold` 后原样保留。
pub fn variants(s: &str) -> Vec<String> {
    // 每个组合是（首字母串，全拼串）；每步都截到上限，第一项是各字的默认读音。
    let mut combos: Vec<(String, String)> = vec![(String::new(), String::new())];
    let mut any = false;
    for c in s.chars() {
        match c.to_pinyin_multi() {
            Some(multi) => {
                any = true;
                let mut reads: Vec<(&'static str, &'static str)> = Vec::new();
                for p in multi {
                    let (plain, first) = (p.plain(), p.first_letter());
                    if !reads.iter().any(|r| r.0 == plain) {
                        reads.push((first, plain));
                    }
                }
                let mut next = Vec::with_capacity(MAX_VARIANTS);
                'outer: for (ini, full) in &combos {
                    for (f, p) in &reads {
                        if next.len() >= MAX_VARIANTS {
                            break 'outer;
                        }
                        next.push((format!("{ini}{f}"), format!("{full}{p}")));
                    }
                }
                combos = next;
            }
            None => {
                let folded = fold(c.encode_utf8(&mut [0; 4]));
                for (ini, full) in &mut combos {
                    ini.push_str(&folded);
                    full.push_str(&folded);
                }
            }
        }
    }
    if !any {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    for (ini, full) in combos {
        for v in [ini, full] {
            if out.len() < MAX_VARIANTS && !out.contains(&v) {
                out.push(v);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_and_full() {
        let v = variants("角色设计");
        assert!(v.contains(&"jssj".to_string()));
        assert!(v.contains(&"juesesheji".to_string()));
    }

    #[test]
    fn heteronyms() {
        let v = variants("重庆");
        assert!(v.contains(&"zq".to_string()));
        assert!(v.contains(&"cq".to_string()));
    }

    #[test]
    fn no_hanzi_is_empty() {
        assert!(variants("abc").is_empty());
        assert!(variants("").is_empty());
        assert!(variants("123_x").is_empty());
    }

    #[test]
    fn keeps_non_hanzi_folded() {
        let v = variants("角色Ａ_v2");
        assert!(v.contains(&"jsa_v2".to_string()));
        assert!(v.contains(&"juesea_v2".to_string()));
    }

    #[test]
    fn combinatorial_cap() {
        let v = variants("重重重重重重重重重重重重重重重重重重重重");
        assert!(!v.is_empty() && v.len() <= MAX_VARIANTS);
    }
}
