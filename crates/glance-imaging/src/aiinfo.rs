//! AI 生图信息：Stable Diffusion WebUI 与 ComfyUI 写在图片里的提示词。
//! 只收内存字节；PNG 读 `tEXt` / `zTXt` / `iTXt`，JPEG / WebP 读 EXIF 的 UserComment。
//! 只读不改字节；任何读不出的情形都当作“没有”，不报错、不 panic。

use serde::Serialize;
use serde_json::Value;

/// 文本块（解压后）的字节上限。
pub const MAX_TEXT: usize = 1 << 20;
/// 提示词存下来的字节上限。
pub const MAX_PROMPT: usize = 8 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AiTool {
    WebUi,
    ComfyUi,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiInfo {
    pub tool: AiTool,
    pub prompt: String,
    pub negative: Option<String>,
}

/// 从图片字节里读 AI 生图信息；不是 PNG / JPEG / WebP 或没有相关信息返回 `None`。
pub fn read(bytes: &[u8]) -> Option<AiInfo> {
    // 依赖库解析的是不可信字节：万一 panic 也只当作没有。
    std::panic::catch_unwind(|| read_inner(bytes))
        .ok()
        .flatten()
}

fn read_inner(bytes: &[u8]) -> Option<AiInfo> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return read_png(bytes);
    }
    let tiff = if bytes.starts_with(&[0xFF, 0xD8]) {
        jpeg_exif(bytes)?
    } else if bytes.get(..4) == Some(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        webp_exif(bytes)?
    } else {
        return None;
    };
    let (raw, big) = crate::exifblob::user_comment(tiff)?;
    parse_webui(&decode_user_comment(raw, big)?, true)
}

// ---------- PNG ----------

fn read_png(bytes: &[u8]) -> Option<AiInfo> {
    let mut dec = png::Decoder::new_with_limits(
        std::io::Cursor::new(bytes),
        png::Limits {
            bytes: 4 * MAX_TEXT,
        },
    );
    dec.set_ignore_text_chunk(false);
    // 只读到图像数据之前的信息块；不解码像素。
    let reader = dec.read_info().ok()?;
    let info = reader.info();
    let (mut parameters, mut prompt, mut workflow) = (None, None, None);
    // 所有压缩块合计最多解压这么多：恶意文件塞很多小块也只花有限的 CPU。
    let mut budget = 4 * MAX_TEXT;
    for c in &info.uncompressed_latin1_text {
        if let Some(slot) = slot_for(&c.keyword, &mut parameters, &mut prompt, &mut workflow) {
            *slot = Some(c.text.clone()).filter(|t| t.len() <= MAX_TEXT);
        }
    }
    for c in &info.compressed_latin1_text {
        if budget == 0 {
            break;
        }
        if let Some(slot) = slot_for(&c.keyword, &mut parameters, &mut prompt, &mut workflow) {
            let mut c = c.clone();
            budget = budget.saturating_sub(MAX_TEXT);
            *slot = c
                .decompress_text_with_limit(MAX_TEXT)
                .ok()
                .and_then(|_| c.get_text().ok());
        }
    }
    for c in &info.utf8_text {
        if budget == 0 {
            break;
        }
        if let Some(slot) = slot_for(&c.keyword, &mut parameters, &mut prompt, &mut workflow) {
            let mut c = c.clone();
            if c.compressed {
                budget = budget.saturating_sub(MAX_TEXT);
            }
            *slot = c
                .decompress_text_with_limit(MAX_TEXT)
                .ok()
                .and_then(|_| c.get_text().ok())
                .filter(|t| t.len() <= MAX_TEXT);
        }
    }
    if let Some(t) = parameters {
        return parse_webui(&t, false);
    }
    if let Some(i) = prompt.as_deref().and_then(parse_comfy_api) {
        return Some(i);
    }
    workflow.and_then(|t| parse_comfy_workflow(&t))
}

/// 关键字是关心的三个之一、且对应的位置还空着才返回它；其余（含同名的后到者）一律跳过，
/// 这样在克隆与解压之前就把无关块挡掉了。
fn slot_for<'a>(
    key: &str,
    parameters: &'a mut Option<String>,
    prompt: &'a mut Option<String>,
    workflow: &'a mut Option<String>,
) -> Option<&'a mut Option<String>> {
    let slot = match key {
        "parameters" => parameters,
        "prompt" => prompt,
        "workflow" => workflow,
        _ => return None,
    };
    slot.is_none().then_some(slot)
}

// ---------- JPEG / WebP 里的 EXIF ----------

/// 顺着 JPEG 段找带 `Exif\0\0` 的 APP1，返回其 TIFF 部分。遇到图像数据就停。
fn jpeg_exif(b: &[u8]) -> Option<&[u8]> {
    let mut pos = 2;
    loop {
        if *b.get(pos)? != 0xFF {
            return None;
        }
        let marker = *b.get(pos + 1)?;
        if marker == 0xFF {
            pos += 1; // 填充字节
            continue;
        }
        if marker == 0xD9 || marker == 0xDA {
            return None;
        }
        if marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
            pos += 2; // 无长度的标记
            continue;
        }
        let len = u16::from_be_bytes([*b.get(pos + 2)?, *b.get(pos + 3)?]) as usize;
        if len < 2 {
            return None;
        }
        let body = b.get(pos + 4..pos + 2 + len)?;
        if marker == 0xE1
            && let Some(t) = body.strip_prefix(b"Exif\0\0")
        {
            return Some(t);
        }
        pos += 2 + len;
    }
}

/// 在 RIFF 的块里找 `EXIF`（有的写法带 `Exif\0\0` 前缀，去掉）。
fn webp_exif(b: &[u8]) -> Option<&[u8]> {
    let mut pos = 12;
    while pos + 8 <= b.len() {
        let size = u32::from_le_bytes(b[pos + 4..pos + 8].try_into().ok()?) as usize;
        let body = b.get(pos + 8..(pos + 8).checked_add(size)?)?;
        if &b[pos..pos + 4] == b"EXIF" {
            return Some(body.strip_prefix(b"Exif\0\0").unwrap_or(body));
        }
        pos = (pos + 8).checked_add(size)?.checked_add(size & 1)?;
    }
    None
}

/// UserComment：8 字节编码头（`ASCII` / `UNICODE`），其后是内容；没有头的当 UTF-8。
fn decode_user_comment(raw: &[u8], big: bool) -> Option<String> {
    let text = if let Some(body) = raw.strip_prefix(b"UNICODE\0") {
        decode_utf16(body, big)?
    } else if let Some(body) = raw.strip_prefix(b"ASCII\0\0\0") {
        String::from_utf8_lossy(body).into_owned()
    } else if raw.starts_with(b"JIS\0\0\0\0\0") || raw.starts_with(&[0; 8]) {
        return None;
    } else {
        String::from_utf8(raw.to_vec()).ok()?
    };
    let text = text.trim_end_matches(['\0', ' ']).to_string();
    (text.len() <= MAX_TEXT).then_some(text)
}

/// UTF-16：有 BOM 听 BOM；没有时按偶数位与奇数位上的零字节多少猜（WebUI 写的是大端，
/// 规范说跟 TIFF 字节序，两种都见过），猜不出来才用 TIFF 字节序。
fn decode_utf16(b: &[u8], tiff_big: bool) -> Option<String> {
    let (b, big) = match b {
        [0xFE, 0xFF, rest @ ..] => (rest, true),
        [0xFF, 0xFE, rest @ ..] => (rest, false),
        _ => {
            let even = b.iter().step_by(2).filter(|&&x| x == 0).count();
            let odd = b.iter().skip(1).step_by(2).filter(|&&x| x == 0).count();
            (b, if even != odd { even > odd } else { tiff_big })
        }
    };
    let units = b.chunks_exact(2).map(|c| {
        let a = [c[0], c[1]];
        if big {
            u16::from_be_bytes(a)
        } else {
            u16::from_le_bytes(a)
        }
    });
    char::decode_utf16(units)
        .collect::<Result<String, _>>()
        .ok()
}

// ---------- WebUI ----------

/// `parameters` 文本：`Negative prompt:` 之前是正向，之后到 `Steps:` 行之前是反向。
/// `need_marker` 为真时（UserComment）既没有 `Negative prompt:` 也没有 `Steps:` 就不算。
fn parse_webui(text: &str, need_marker: bool) -> Option<AiInfo> {
    const NEG: &str = "Negative prompt:";
    let steps = line_start(text, "Steps:");
    let neg = line_start(text, NEG);
    if need_marker && steps.is_none() && neg.is_none() {
        return None;
    }
    let end = steps.unwrap_or(text.len());
    let (positive, negative) = match neg.filter(|&n| n <= end) {
        Some(n) => (&text[..n], Some(&text[n + NEG.len()..end])),
        None => (&text[..end], None),
    };
    let prompt = clean(positive)?;
    Some(AiInfo {
        tool: AiTool::WebUi,
        prompt,
        negative: negative.and_then(clean),
    })
}

/// `pat` 出现在某一行行首的位置（含文本开头）。
fn line_start(text: &str, pat: &str) -> Option<usize> {
    if text.starts_with(pat) {
        return Some(0);
    }
    let mut from = 0;
    while let Some(i) = text[from..].find(pat) {
        let at = from + i;
        if text.as_bytes().get(at.wrapping_sub(1)) == Some(&b'\n') {
            return Some(at);
        }
        from = at + pat.len();
    }
    None
}

/// 去首尾空白；空则 `None`；超过 `MAX_PROMPT` 字节按字符边界截断。
fn clean(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let mut end = s.len().min(MAX_PROMPT);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    Some(s[..end].to_string())
}

// ---------- ComfyUI ----------

fn parse_json(text: &str) -> Option<Value> {
    // 文本已在 MAX_TEXT 以内；serde_json 自带递归深度上限（128）。
    serde_json::from_str(text).ok()
}

fn comfy(prompt: String, negative: Option<String>) -> Option<AiInfo> {
    Some(AiInfo {
        tool: AiTool::ComfyUi,
        prompt: clean(&prompt)?,
        negative: negative.and_then(|n| clean(&n)),
    })
}

/// API 图：`{节点号: {class_type, inputs}}`。有采样器的 `positive` / `negative` 连线就顺着取；
/// 否则收集 `CLIPTextEncode` 类（没有就是所有）节点里 `inputs.text` 的字符串，换行连起来。
fn parse_comfy_api(text: &str) -> Option<AiInfo> {
    let v = parse_json(text)?;
    let nodes = v.as_object()?;
    let text_of = |id: &Value| -> Option<String> {
        let node = nodes.get(id.as_array()?.first()?.as_str()?)?;
        Some(node.get("inputs")?.get("text")?.as_str()?.to_string())
    };
    for node in nodes.values() {
        let Some(inputs) = node.get("inputs") else {
            continue;
        };
        if let Some(pos) = inputs.get("positive").and_then(text_of) {
            return comfy(pos, inputs.get("negative").and_then(text_of));
        }
    }
    let texts = |only_clip: bool| -> Vec<String> {
        nodes
            .values()
            .filter(|n| {
                !only_clip
                    || n.get("class_type")
                        .and_then(Value::as_str)
                        .is_some_and(|c| c.starts_with("CLIPTextEncode"))
            })
            .filter_map(|n| n.get("inputs")?.get("text")?.as_str().map(str::to_string))
            .filter(|t| !t.trim().is_empty())
            .collect()
    };
    let mut found = texts(true);
    if found.is_empty() {
        found = texts(false);
    }
    comfy(found.join("\n"), None)
}

/// 工作流：`{"nodes":[{type, widgets_values}]}`，取 `CLIPTextEncode` 类节点的字符串值。
fn parse_comfy_workflow(text: &str) -> Option<AiInfo> {
    let v = parse_json(text)?;
    let found: Vec<&str> = v
        .get("nodes")?
        .as_array()?
        .iter()
        .filter(|n| {
            n.get("type")
                .and_then(Value::as_str)
                .is_some_and(|t| t.starts_with("CLIPTextEncode"))
        })
        .filter_map(|n| n.get("widgets_values")?.as_array())
        .flatten()
        .filter_map(Value::as_str)
        .filter(|t| !t.trim().is_empty())
        .collect();
    comfy(found.join("\n"), None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use png::text_metadata::{ITXtChunk, ZTXtChunk};

    const WEBUI: &str = "cyber ronin, neon\nNegative prompt: blurry\nSteps: 20, Sampler: Euler";

    #[derive(Clone, Copy)]
    enum Kind {
        Text,
        ZText,
        IText,
        ITextCompressed,
    }

    fn png_with(chunks: &[(&str, &str, Kind)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, 1, 1);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().unwrap();
        for (k, v, kind) in chunks {
            match kind {
                Kind::Text => w
                    .write_text_chunk(&png::text_metadata::TEXtChunk::new(*k, *v))
                    .unwrap(),
                Kind::ZText => {
                    let mut c = ZTXtChunk::new(*k, *v);
                    c.compress_text().unwrap();
                    w.write_text_chunk(&c).unwrap();
                }
                Kind::IText => w.write_text_chunk(&ITXtChunk::new(*k, *v)).unwrap(),
                Kind::ITextCompressed => {
                    let mut c = ITXtChunk::new(*k, *v);
                    c.compress_text().unwrap();
                    w.write_text_chunk(&c).unwrap();
                }
            }
        }
        w.write_image_data(&[0, 0, 0, 0]).unwrap();
        w.finish().unwrap();
        out
    }

    /// 小端 TIFF：IFD0 只指向 Exif 子目录，子目录只有 UserComment。
    fn tiff_with_comment(comment: &[u8]) -> Vec<u8> {
        let mut t = b"II*\0".to_vec();
        t.extend(8u32.to_le_bytes());
        t.extend(1u16.to_le_bytes());
        t.extend(0x8769u16.to_le_bytes());
        t.extend(4u16.to_le_bytes());
        t.extend(1u32.to_le_bytes());
        t.extend(26u32.to_le_bytes());
        t.extend(0u32.to_le_bytes());
        assert_eq!(t.len(), 26);
        t.extend(1u16.to_le_bytes());
        t.extend(0x9286u16.to_le_bytes());
        t.extend(7u16.to_le_bytes());
        t.extend((comment.len() as u32).to_le_bytes());
        t.extend(44u32.to_le_bytes());
        t.extend(0u32.to_le_bytes());
        assert_eq!(t.len(), 44);
        t.extend(comment);
        t
    }

    fn jpeg_with_tiff(tiff: &[u8]) -> Vec<u8> {
        let mut j = vec![0xFF, 0xD8, 0xFF, 0xE1];
        j.extend(((tiff.len() + 8) as u16).to_be_bytes());
        j.extend(b"Exif\0\0");
        j.extend(tiff);
        j.extend([0xFF, 0xD9]);
        j
    }

    fn webp_with_tiff(tiff: &[u8]) -> Vec<u8> {
        let mut body = b"WEBP".to_vec();
        body.extend(b"EXIF");
        body.extend((tiff.len() as u32).to_le_bytes());
        body.extend(tiff);
        if tiff.len() % 2 == 1 {
            body.push(0);
        }
        let mut w = b"RIFF".to_vec();
        w.extend((body.len() as u32).to_le_bytes());
        w.extend(body);
        w
    }

    fn unicode_comment(s: &str, be: bool) -> Vec<u8> {
        let mut c = b"UNICODE\0".to_vec();
        for u in s.encode_utf16() {
            c.extend(if be { u.to_be_bytes() } else { u.to_le_bytes() });
        }
        c
    }

    #[test]
    fn webui_parameters() {
        let b = png_with(&[("parameters", WEBUI, Kind::Text)]);
        let info = read(&b).unwrap();
        assert_eq!(info.tool, AiTool::WebUi);
        assert_eq!(info.prompt, "cyber ronin, neon");
        assert_eq!(info.negative.as_deref(), Some("blurry"));
    }

    #[test]
    fn webui_without_negative() {
        let b = png_with(&[("parameters", "a cat\nSteps: 20, Seed: 1", Kind::Text)]);
        let info = read(&b).unwrap();
        assert_eq!(info.prompt, "a cat");
        assert_eq!(info.negative, None);
    }

    #[test]
    fn webui_ztxt() {
        let b = png_with(&[("parameters", WEBUI, Kind::ZText)]);
        assert_eq!(read(&b).unwrap().prompt, "cyber ronin, neon");
    }

    #[test]
    fn webui_itxt_compressed() {
        let text = "赛博浪人, neon\nNegative prompt: blurry\nSteps: 20";
        let b = png_with(&[("parameters", text, Kind::ITextCompressed)]);
        let info = read(&b).unwrap();
        assert_eq!(info.prompt, "赛博浪人, neon");
        assert_eq!(info.negative.as_deref(), Some("blurry"));
        let b = png_with(&[("parameters", text, Kind::IText)]);
        assert_eq!(read(&b).unwrap().prompt, "赛博浪人, neon");
    }

    #[test]
    fn comfy_prompt_json() {
        let json = r#"{"3":{"class_type":"CLIPTextEncode","inputs":{"text":"masterpiece, ronin"}},"4":{"class_type":"KSampler","inputs":{"seed":1}}}"#;
        let b = png_with(&[("prompt", json, Kind::Text)]);
        let info = read(&b).unwrap();
        assert_eq!(info.tool, AiTool::ComfyUi);
        assert!(info.prompt.contains("masterpiece, ronin"));
    }

    #[test]
    fn comfy_follows_sampler_links() {
        let json = r#"{
          "6":{"class_type":"CLIPTextEncode","inputs":{"text":"neg words"}},
          "7":{"class_type":"CLIPTextEncode","inputs":{"text":"pos words"}},
          "9":{"class_type":"KSampler","inputs":{"positive":["7",0],"negative":["6",0]}}}"#;
        let b = png_with(&[("prompt", json, Kind::Text)]);
        let info = read(&b).unwrap();
        assert_eq!(info.prompt, "pos words");
        assert_eq!(info.negative.as_deref(), Some("neg words"));
    }

    #[test]
    fn comfy_workflow_only() {
        let json = r#"{"nodes":[{"type":"KSampler","widgets_values":[1,"x"]},{"type":"CLIPTextEncode","widgets_values":["a cat"]}]}"#;
        let b = png_with(&[("workflow", json, Kind::Text)]);
        let info = read(&b).unwrap();
        assert_eq!(info.tool, AiTool::ComfyUi);
        assert_eq!(info.prompt, "a cat");
    }

    #[test]
    fn jpeg_user_comment_unicode() {
        for be in [true, false] {
            let t = tiff_with_comment(&unicode_comment(WEBUI, be));
            let info = read(&jpeg_with_tiff(&t)).unwrap();
            assert_eq!(info.tool, AiTool::WebUi);
            assert_eq!(info.prompt, "cyber ronin, neon");
            assert_eq!(info.negative.as_deref(), Some("blurry"));
        }
    }

    #[test]
    fn jpeg_user_comment_ascii_and_webp() {
        let mut c = b"ASCII\0\0\0".to_vec();
        c.extend(WEBUI.as_bytes());
        let t = tiff_with_comment(&c);
        assert_eq!(
            read(&jpeg_with_tiff(&t)).unwrap().prompt,
            "cyber ronin, neon"
        );
        assert_eq!(
            read(&webp_with_tiff(&t)).unwrap().prompt,
            "cyber ronin, neon"
        );
    }

    #[test]
    fn ordinary_user_comment_is_none() {
        let mut c = b"ASCII\0\0\0".to_vec();
        c.extend(b"holiday in Rome");
        assert!(read(&jpeg_with_tiff(&tiff_with_comment(&c))).is_none());
    }

    #[test]
    fn bad_json_is_none() {
        let b = png_with(&[("prompt", "{not json", Kind::Text)]);
        assert!(read(&b).is_none());
        let b = png_with(&[("workflow", "[1,2", Kind::Text)]);
        assert!(read(&b).is_none());
    }

    #[test]
    fn oversized_text_is_none() {
        let big = format!("{}\nSteps: 1", "a".repeat(MAX_TEXT + 1));
        assert!(read(&png_with(&[("parameters", &big, Kind::Text)])).is_none());
        assert!(read(&png_with(&[("parameters", &big, Kind::ZText)])).is_none());
    }

    #[test]
    fn prompt_truncated_to_max() {
        // 每个字 3 字节；上限不是 3 的倍数的余数落在字符中间时必须退回边界。
        let long = "字".repeat(MAX_PROMPT);
        let b = png_with(&[("parameters", &format!("{long}\nSteps: 1"), Kind::IText)]);
        let p = read(&b).unwrap().prompt;
        assert!(p.len() <= MAX_PROMPT && MAX_PROMPT - p.len() < 3);
        assert!(p.chars().all(|c| c == '字'));
    }

    #[test]
    fn many_irrelevant_compressed_chunks_are_cheap() {
        let zeros = "\0".repeat(MAX_TEXT);
        let chunks: Vec<(String, Kind)> =
            (0..200).map(|_| ("x".to_string(), Kind::ZText)).collect();
        let list: Vec<(&str, &str, Kind)> = chunks
            .iter()
            .map(|(k, kind)| (k.as_str(), zeros.as_str(), *kind))
            .collect();
        let b = png_with(&list);
        let t = std::time::Instant::now();
        assert!(read(&b).is_none());
        assert!(
            t.elapsed() < std::time::Duration::from_secs(1),
            "{:?}",
            t.elapsed()
        );
    }

    #[test]
    fn duplicate_parameters_first_wins() {
        let b = png_with(&[
            ("parameters", WEBUI, Kind::Text),
            ("parameters", "other\nSteps: 1", Kind::ZText),
            ("parameters", "third\nSteps: 1", Kind::IText),
        ]);
        assert_eq!(read(&b).unwrap().prompt, "cyber ronin, neon");
    }

    #[test]
    fn plain_png_is_none() {
        assert!(read(&png_with(&[("Software", "x", Kind::Text)])).is_none());
        assert!(read(&png_with(&[])).is_none());
    }

    #[test]
    fn garbage_is_none() {
        assert!(read(b"").is_none());
        assert!(read(b"\x89PNG\r\n\x1a\n").is_none());
        assert!(read(&[0xFF, 0xD8, 0xFF, 0xE1, 0xFF, 0xFF]).is_none());
        assert!(read(b"RIFF\xff\xff\xff\xffWEBPEXIF\xff\xff\xff\xff").is_none());
    }

    #[test]
    fn serializes_camel_case() {
        let i = AiInfo {
            tool: AiTool::ComfyUi,
            prompt: "p".into(),
            negative: None,
        };
        assert_eq!(
            serde_json::to_string(&i).unwrap(),
            r#"{"tool":"comfyui","prompt":"p","negative":null}"#
        );
        assert_eq!(serde_json::to_string(&AiTool::WebUi).unwrap(), r#""webui""#);
    }
}
