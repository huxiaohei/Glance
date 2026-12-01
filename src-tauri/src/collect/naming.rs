//! 从网址与页面标题推导收集到的图片的文件名（纯函数）。

use crate::fileops::paste::valid_stamp;

const RESERVED: [&str; 4] = ["CON", "PRN", "AUX", "NUL"];

const MEANINGLESS: [&str; 11] = [
    "image", "img", "photo", "picture", "download", "unnamed", "untitled", "file", "default",
    "original", "large",
];

const MAX_BYTES: usize = 200;

/// 能用来伪装文件名的不可见格式字符（方向控制、零宽等）。
fn is_spoofing(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}'
        | '\u{2066}'..='\u{2069}' | '\u{FEFF}' | '\u{2028}' | '\u{2029}')
}

fn is_reserved(stem: &str) -> bool {
    let first = stem
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    if RESERVED.contains(&first.as_str()) {
        return true;
    }
    let b = first.as_bytes();
    b.len() == 4
        && (first.starts_with("COM") || first.starts_with("LPT"))
        && (b'1'..=b'9').contains(&b[3])
}

fn trim_edges(s: &str) -> &str {
    s.trim_matches(|c: char| c == ' ' || c == '.')
}

/// 去掉不能进文件名的字符，按字符截断，避开 Windows 保留设备名。
pub fn clean(raw: &str, max_chars: usize) -> String {
    let filtered: String = raw
        .chars()
        .filter(|c| !c.is_control() && !is_spoofing(*c) && !"\\/:*?\"<>|".contains(*c))
        .collect();
    let trimmed = trim_edges(&filtered);
    let mut cut: String = trimmed.chars().take(max_chars).collect();
    while cut.len() > MAX_BYTES {
        cut.pop();
    }
    let mut out = trim_edges(&cut).to_string();
    if is_reserved(&out) {
        out.push('_');
    }
    out
}

pub fn looks_meaningless(stem: &str) -> bool {
    if stem.is_empty() {
        return true;
    }
    let lower = stem.to_lowercase();
    if MEANINGLESS.contains(&lower.as_str()) {
        return true;
    }
    let len = stem.chars().count();
    if len >= 16
        && stem
            .chars()
            .all(|c| c.is_ascii_hexdigit() || c == '-' || c == '_')
    {
        return true;
    }
    len >= 20
        && !stem.chars().any(|c| matches!(c, ' ' | '-' | '_' | '.'))
        && stem.chars().any(|c| c.is_alphabetic())
        && stem.chars().any(|c| c.is_ascii_digit())
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && b[i + 1].is_ascii_hexdigit()
            && b[i + 2].is_ascii_hexdigit()
        {
            let h = std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("00");
            out.push(u8::from_str_radix(h, 16).unwrap_or(0));
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

pub fn stem_from_url(url: &str) -> Option<String> {
    let lower = url.get(..8).unwrap_or(url).to_ascii_lowercase();
    let rest = if lower.starts_with("https://") {
        &url[8..]
    } else if lower.starts_with("http://") {
        &url[7..]
    } else {
        return None;
    };
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    let path = rest.split_once('/').map_or("", |(_, p)| p);
    let last = path.rsplit('/').next().unwrap_or("");
    let decoded = percent_decode(last);
    let stem = match decoded.rfind('.') {
        Some(i) => &decoded[..i],
        None => decoded.as_str(),
    };
    let cleaned = clean(stem, 80);
    if looks_meaningless(&cleaned) {
        None
    } else {
        Some(cleaned)
    }
}

pub fn file_stem(image_url: &str, title: &str) -> String {
    if let Some(s) = stem_from_url(image_url) {
        return s;
    }
    let t = clean(title, 60);
    if !looks_meaningless(&t) {
        return t;
    }
    "image".to_string()
}

pub fn screenshot_name(shot: &str) -> Option<String> {
    valid_stamp(shot).then(|| format!("screenshot_{shot}.png"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_stem_cases() {
        let long = format!("https://x.com/{}.jpg", "名".repeat(100));
        let cases: Vec<(String, &str, String)> = vec![
            (
                "https://cdn.x.com/a/cyber_ronin_03.jpg?w=200#f".into(),
                "T",
                "cyber_ronin_03".into(),
            ),
            (
                "https://x.com/%E8%A7%92%E8%89%B2.png".into(),
                "T",
                "角色".into(),
            ),
            (
                "https://x.com/image".into(),
                "Cyber Ronin — 概念设定集",
                "Cyber Ronin — 概念设定集".into(),
            ),
            (
                "https://x.com/3f9a2c1d8e7b6a5f4e3d.jpg".into(),
                "页",
                "页".into(),
            ),
            (
                "https://x.com/AbC123xYz789QwE456rTy0.webp".into(),
                "页",
                "页".into(),
            ),
            ("data:image/png;base64,AAAA".into(), "页", "页".into()),
            ("https://x.com/a:b*c?.jpg".into(), "T", "abc".into()),
            (long, "T", "名".repeat(66)),
            ("https://x.com/CON.jpg".into(), "T", "CON_".into()),
            ("https://x.com/nul.tar.gz".into(), "T", "nul.tar_".into()),
            ("https://x.com/...hidden.png".into(), "T", "hidden".into()),
            ("https://x.com/%2E%2E.png".into(), "T", "T".into()),
            ("https://x.com/image".into(), "", "image".into()),
            ("https://x.com/".into(), "***", "image".into()),
            ("javascript:alert(1)".into(), "页", "页".into()),
        ];
        for (url, title, expected) in cases {
            assert_eq!(file_stem(&url, title), expected, "url={url} title={title}");
        }
    }

    #[test]
    fn screenshot_names() {
        assert_eq!(
            screenshot_name("20261202_143200"),
            Some("screenshot_20261202_143200.png".to_string())
        );
        assert_eq!(screenshot_name("2026-12-02"), None);
        assert_eq!(screenshot_name("../x"), None);
    }

    #[test]
    fn clean_reserved_and_edges() {
        assert_eq!(clean("com1", 10), "com1_");
        assert_eq!(clean("lpt9.txt", 10), "lpt9.txt_");
        assert_eq!(clean("com0", 10), "com0");
        assert_eq!(clean(" .a. ", 10), "a");
        assert_eq!(clean("abc.def", 4), "abc");
        assert_eq!(clean("***", 10), "");
        assert_eq!(clean("CON .x", 10), "CON .x_");
        assert!(!clean("a\u{202E}gpj.exe", 20).contains('\u{202E}'));
        let e = clean(&"😀".repeat(80), 80);
        assert!(!e.is_empty() && e.len() <= 200);
        assert_eq!(
            stem_from_url("HTTP://x.com/abc_photo.jpg"),
            Some("abc_photo".to_string())
        );
    }

    #[test]
    fn percent_decode_fallbacks() {
        assert_eq!(percent_decode("%FF"), "%FF");
        assert_eq!(percent_decode("a%2"), "a%2");
        assert_eq!(percent_decode("%zz"), "%zz");
        assert_eq!(percent_decode("a%20b"), "a b");
        assert_eq!(percent_decode("%+f"), "%+f");
    }
}
