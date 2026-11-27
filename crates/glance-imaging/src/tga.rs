//! TGA 没有签名，只能靠 18 字节文件头的逐项校验来认。

/// 文件头是否像 TGA。规则见设计 §4.1；文件尾的 `TRUEVISION-XFILE.` 不参与判断。
pub(crate) fn looks_like_tga(head: &[u8]) -> bool {
    if head.len() < 18 {
        return false;
    }
    let map_type = head[1];
    let img_type = head[2];
    let map_depth = head[7];
    let width = u16::from_le_bytes([head[12], head[13]]);
    let height = u16::from_le_bytes([head[14], head[15]]);
    let depth = head[16];
    let desc = head[17];
    if map_type > 1 {
        return false;
    }
    // 图像类型与调色板类型、位深的搭配
    let depth_ok = match (img_type, map_type) {
        (1 | 9, 1) => matches!(depth, 8 | 16),
        (2 | 10, 0) => matches!(depth, 15 | 16 | 24 | 32),
        (3 | 11, 0) => matches!(depth, 8 | 16),
        _ => false,
    };
    if !depth_ok {
        return false;
    }
    if map_type == 1 && !matches!(map_depth, 15 | 16 | 24 | 32) {
        return false;
    }
    if width == 0 || height == 0 {
        return false;
    }
    // 描述字节：低 4 位是透明位数，最高两位保留为 0
    desc >> 6 == 0 && (desc & 0x0F) <= depth
}
