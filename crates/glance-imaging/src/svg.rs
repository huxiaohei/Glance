//! SVG 文本判断（解码在后面的任务里加）。

/// 内容是否像 SVG：去掉 UTF-8 BOM 与前导 ASCII 空白后以 `<` 开头，
/// 且在前 1024 字节里找得到 `<svg`（区分大小写，后面紧跟空白或 `>`）。
/// 只认 UTF-8 / ASCII 文本。查找范围固定为前 1024 字节，与传入长度无关，
/// 这样只读了文件头的调用方与读了整个文件的调用方结论一致。
pub fn is_svg_text(bytes: &[u8]) -> bool {
    const SCAN: usize = 1024;
    let bytes = &bytes[..bytes.len().min(SCAN)];
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let start = bytes
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(bytes.len());
    let body = &bytes[start..];
    if body.first() != Some(&b'<') {
        return false;
    }
    body.windows(5)
        .any(|w| &w[..4] == b"<svg" && (w[4].is_ascii_whitespace() || w[4] == b'>'))
}
