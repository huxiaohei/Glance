//! Glance 图像解码与处理核心库（纯 Rust 接口，不依赖 Tauri）。

pub mod aiinfo;
mod crop;
mod edit;
mod encode;
mod error;
mod exifblob;
mod features;
pub mod heif;
mod jpegsmall;
pub mod psd;
mod oklab;
mod palette;
mod phash;
mod quantize;
pub mod raster;
mod removebg;
pub mod svg;
pub mod tga;
pub mod tiffhead;
#[cfg(any(test, feature = "testkit"))]
pub mod testkit;
mod thumb;

pub use encode::{
    MAX_JPEG_EXIF, RgbaView, encode_jpeg, encode_png_fast, encode_png_lossless, encode_png_lossy, encode_png_stored,
    encode_webp,
};
pub use edit::{
    EditParams, Encoded, OutFormat, PngMode, SrcFormat, apply, downscale, out_dims, src_format_of,
};
pub use aiinfo::{AiInfo, AiTool};
pub use crop::{CropRect, crop_rgba, orient, oriented_dims};
pub use oklab::{Lab, delta_e, oklab_to_srgb, pack_lab, srgb_to_oklab, unpack_lab};
pub use palette::{
    ColorTarget, Palette, Preset, Swatch, color_matches, color_score, dominant_colors,
};
pub use features::{Features, NEAR_DUP_MAX, NEAR_DUP_RATIO, SIMILAR_MAX, features};
pub use jpegsmall::jpeg_small;
pub use phash::{hamming, is_flat, pair_distance, phash, phash_center};
pub use quantize::quantize;
pub use removebg::{RemoveBg, pick, remove_bg};
pub use error::ImagingError;
pub use exifblob::normalize_exif;
pub use svg::SvgSize;
pub use thumb::{
    Decoded, DecodedWithIcc, Thumbnail, decode_rgba, decode_rgba_icc, make_thumbnail,
    thumbnail_from_rgba,
};
