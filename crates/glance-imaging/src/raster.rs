//! 按内容认位图格式（不看扩展名）。

/// 内容识别出的位图格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RasterKind {
    Png,
    Jpeg,
    WebP,
    Gif,
    Bmp,
    Tiff,
    Ico,
}

/// 只看文件头；认不出（含无签名的 TGA）返回 None。
pub fn guess_raster(bytes: &[u8]) -> Option<RasterKind> {
    use image::ImageFormat as F;
    Some(match image::guess_format(bytes).ok()? {
        F::Png => RasterKind::Png,
        F::Jpeg => RasterKind::Jpeg,
        F::WebP => RasterKind::WebP,
        F::Gif => RasterKind::Gif,
        F::Bmp => RasterKind::Bmp,
        F::Tiff => RasterKind::Tiff,
        F::Ico => RasterKind::Ico,
        _ => return None,
    })
}
