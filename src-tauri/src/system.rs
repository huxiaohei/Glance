//! 与系统交互的命令：复制图片、复制路径到剪贴板，在访达 / 资源管理器中显示。
//! 命令只从 `FileId` 换算路径，路径字符串不回到前端；主体写成不依赖剪贴板的函数以便测试。

use std::sync::Arc;

use glance_imaging::Decoded;
use serde::Deserialize;
use tauri::image::Image;
use tauri::{AppHandle, State};
use tauri_plugin_clipboard_manager::ClipboardExt;

use crate::catalog::details::{gps_of, image_details_with_ai};
use crate::catalog::gps;
use crate::catalog::registry::{FileId, Registry};
use crate::catalog::source::read_image;
use crate::decode::{DecodeError, Decoder};
use crate::fileops::fsx::FsError;

/// 复制到剪贴板的图片像素数上限（宽 × 高）。
pub(crate) const CLIPBOARD_MAX_PIXELS: u64 = 100_000_000;

/// 读出并解码要复制的图片。未登记或文件不存在 → NotFound；超过像素上限 → TooLarge；
/// 解码失败 → Other；其他读文件错误按 io 错误归类。
pub fn load_for_clipboard(registry: &Registry, id: u32) -> Result<Decoded, FsError> {
    load_for_clipboard_with(registry, id, &Decoder::SYSTEM)
}

/// 同 [`load_for_clipboard`]，解码依赖由参数传入（测试换成替身）。
fn load_for_clipboard_with(
    registry: &Registry,
    id: u32,
    decoder: &Decoder,
) -> Result<Decoded, FsError> {
    let path = registry.path(FileId(id)).ok_or(FsError::NotFound)?;
    let bytes = read_image(&path)
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::InvalidData => FsError::Other,
            _ => FsError::from(&e),
        })?
        .bytes;
    // 按内容分派：HEIC / AVIF 走系统解码器，本机缺解码器暂且也算 Other。
    // 解码库万一 panic，也只算解不出来
    let decoded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        decoder.decode(&bytes, CLIPBOARD_MAX_PIXELS)
    }))
    .map_err(|_| FsError::Other)?;
    decoded.map(|d| d.decoded).map_err(|e| match e {
        DecodeError::TooLarge => FsError::TooLarge,
        DecodeError::NoCodec | DecodeError::NoPreview | DecodeError::Decode => FsError::Other,
    })
}

/// 已登记的那些 id 的路径，按输入顺序以换行连接，末尾不带换行；未登记的跳过，一个都没有 → NotFound。
pub fn paths_text(registry: &Registry, ids: &[u32]) -> Result<String, FsError> {
    let paths: Vec<String> = ids
        .iter()
        .filter_map(|&id| registry.path(FileId(id)))
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    if paths.is_empty() {
        return Err(FsError::NotFound);
    }
    Ok(paths.join("\n"))
}

/// 读文件、解码和写剪贴板都在命令的工作线程上（arboard 不要求主线程）。
#[tauri::command(async)]
pub fn clipboard_copy_image(
    id: u32,
    app: AppHandle,
    registry: State<'_, Arc<Registry>>,
) -> Result<(), FsError> {
    let d = load_for_clipboard(&registry, id)?;
    let image = Image::new_owned(d.rgba, d.width, d.height);
    app.clipboard()
        .write_image(&image)
        .map_err(|_| FsError::Other)
}

#[tauri::command(async)]
pub fn clipboard_copy_paths(
    ids: Vec<u32>,
    app: AppHandle,
    registry: State<'_, Arc<Registry>>,
) -> Result<(), FsError> {
    let text = paths_text(&registry, &ids)?;
    app.clipboard().write_text(text).map_err(|_| FsError::Other)
}

/// 文件里的拍摄位置，格式化成可粘贴的“纬度, 经度”。未登记或没有位置 → NotFound。
/// 每次都重新读文件，不信任任何缓存或前端传来的数值。
pub fn coords_text_of(registry: &Registry, id: u32) -> Result<String, FsError> {
    let path = registry.path(FileId(id)).ok_or(FsError::NotFound)?;
    gps_of(&path)
        .map(|g| gps::copy_text(&g))
        .ok_or(FsError::NotFound)
}

/// 文件里的 AI 生图提示词（正向）。未登记或没有 AI 生图信息 → NotFound。
/// 每次都重新读文件，前端不传文字。
pub fn ai_prompt_of(registry: &Registry, id: u32) -> Result<String, FsError> {
    let path = registry.path(FileId(id)).ok_or(FsError::NotFound)?;
    image_details_with_ai(&path)
        .and_then(|d| d.ai)
        .map(|a| a.prompt)
        .ok_or(FsError::NotFound)
}

#[tauri::command(async)]
pub fn clipboard_copy_ai_prompt(
    id: u32,
    app: AppHandle,
    registry: State<'_, Arc<Registry>>,
) -> Result<(), FsError> {
    let text = ai_prompt_of(&registry, id)?;
    app.clipboard().write_text(text).map_err(|_| FsError::Other)
}

/// 地图地址，只由文件里的位置拼出；未登记或没有位置 → None。
pub fn maps_url_of(registry: &Registry, id: u32) -> Option<String> {
    let path = registry.path(FileId(id))?;
    gps_of(&path).map(|g| gps::maps_url(&g))
}

#[tauri::command(async)]
pub fn clipboard_copy_coords(
    id: u32,
    app: AppHandle,
    registry: State<'_, Arc<Registry>>,
) -> Result<(), FsError> {
    let text = coords_text_of(&registry, id)?;
    app.clipboard().write_text(text).map_err(|_| FsError::Other)
}

/// 在系统地图应用里打开。只在 macOS 上有动作；其他平台返回 Err，什么也不做。
fn open_in_maps_of(registry: &Registry, id: u32) -> Result<(), String> {
    let url = maps_url_of(registry, id);
    #[cfg(target_os = "macos")]
    {
        let url = url.ok_or_else(|| "no location".to_string())?;
        tauri_plugin_opener::open_url(url, None::<&str>).map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = url;
        Err("only on macOS".into())
    }
}

#[tauri::command(async)]
pub fn open_in_maps(id: u32, registry: State<'_, Arc<Registry>>) -> Result<(), String> {
    open_in_maps_of(&registry, id)
}

/// 在访达 / 资源管理器里选中该文件。
#[tauri::command(async)]
pub fn reveal(id: u32, registry: State<'_, Arc<Registry>>) -> Result<(), FsError> {
    let path = registry.path(FileId(id)).ok_or(FsError::NotFound)?;
    tauri_plugin_opener::reveal_item_in_dir(path).map_err(|_| FsError::Other)
}

/// 缺少的系统解码组件属于哪一种格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CodecKind {
    Heif,
    Avif,
}

// Microsoft Store 里两个组件的商品页。编号是凭记忆写的，尚未核对：
// 发布前必须在 Windows 上实际打开确认（计划任务 9 的实验 E5），核对前不发布。
/// “HEVC Video Extensions”。
pub const HEVC_STORE_URL: &str = "ms-windows-store://pdp/?ProductId=9NMZLZ57R3T7";
/// “AV1 Video Extension”。
pub const AV1_STORE_URL: &str = "ms-windows-store://pdp/?ProductId=9MVZQVXJBQ9V";

/// 种类对应的商店地址；地址只来自上面两个常量，前端传不进任何地址。
fn store_url(kind: CodecKind) -> &'static str {
    match kind {
        CodecKind::Heif => HEVC_STORE_URL,
        CodecKind::Avif => AV1_STORE_URL,
    }
}

/// 打开 Microsoft Store 里对应组件的页面。只在 Windows 上有动作；其他平台返回 Err，什么也不做。
#[tauri::command(async)]
pub fn open_codec_help(kind: CodecKind) -> Result<(), String> {
    #[cfg(windows)]
    {
        tauri_plugin_opener::open_url(store_url(kind), None::<&str>).map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = store_url(kind);
        Err("only on Windows".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_text_joins_registered_paths_with_newlines_and_skips_unknown_ids() {
        let dir = tempfile::tempdir().unwrap();
        let registry = Registry::default();
        let a = registry.register(&dir.path().join("a.png"));
        let b = registry.register(&dir.path().join("b.png"));
        let text = paths_text(&registry, &[b.0, 999, a.0]).unwrap();
        let expected = format!(
            "{}\n{}",
            dir.path().join("b.png").display(),
            dir.path().join("a.png").display()
        );
        assert_eq!(text, expected);
        assert_eq!(paths_text(&registry, &[999, 1000]), Err(FsError::NotFound));
        assert_eq!(paths_text(&registry, &[]), Err(FsError::NotFound));
    }

    #[test]
    fn clipboard_decodes_psd_and_svg() {
        use glance_imaging::psd::PsdMode;
        use glance_imaging::testkit::{PsdSpec, psd};
        let dir = tempfile::tempdir().unwrap();
        let registry = Registry::default();
        let psd_file = dir.path().join("a.psd");
        std::fs::write(
            &psd_file,
            psd(PsdSpec {
                w: 5,
                h: 4,
                mode: PsdMode::Rgb,
                depth: 8,
                channels: 3,
                rle: false,
                merged: true,
                transparent: false,
                icc: None,
                layer_bytes: 2048,
                pixels: vec![9; 3 * 5 * 4],
            }),
        )
        .unwrap();
        let svg_file = dir.path().join("a.svg");
        std::fs::write(
            &svg_file,
            br##"<svg xmlns="http://www.w3.org/2000/svg" width="30" height="20"><rect width="30" height="20" fill="#f00"/></svg>"##,
        )
        .unwrap();
        let d = load_for_clipboard(&registry, registry.register(&psd_file).0).unwrap();
        assert_eq!((d.width, d.height), (5, 4));
        let d = load_for_clipboard(&registry, registry.register(&svg_file).0).unwrap();
        assert_eq!((d.width, d.height), (30, 20));
    }

    #[test]
    fn codec_help_urls_are_fixed() {
        for url in [HEVC_STORE_URL, AV1_STORE_URL] {
            assert!(
                url.starts_with("ms-windows-store://pdp/?ProductId="),
                "{url}"
            );
        }
        assert_eq!(store_url(CodecKind::Heif), HEVC_STORE_URL);
        assert_eq!(store_url(CodecKind::Avif), AV1_STORE_URL);
        // 命令只收种类，没有字符串参数。
        let _: fn(CodecKind) -> Result<(), String> = open_codec_help;
        assert_eq!(
            serde_json::from_value::<CodecKind>(serde_json::json!("heif")).unwrap(),
            CodecKind::Heif
        );
        assert_eq!(
            serde_json::from_value::<CodecKind>(serde_json::json!("avif")).unwrap(),
            CodecKind::Avif
        );
    }

    /// 把名字对应的拍摄位置样张写进临时目录并登记，返回 id。
    fn register_gps_sample(dir: &std::path::Path, registry: &Registry, name: &str) -> u32 {
        use glance_imaging::testkit::{GPS_SAMPLES, gps_exif, jpeg_with_exif};
        let spec = &GPS_SAMPLES.iter().find(|(n, _)| *n == name).unwrap().1;
        let path = dir.join(format!("{name}.jpg"));
        std::fs::write(&path, jpeg_with_exif(&gps_exif(spec))).unwrap();
        registry.register(&path).0
    }

    #[test]
    fn coords_text_of_reads_the_file_again() {
        let dir = tempfile::tempdir().unwrap();
        let reg = Registry::default();
        let id = register_gps_sample(dir.path(), &reg, "north-east");
        assert_eq!(coords_text_of(&reg, id).unwrap(), "31.23042, 121.47370");
    }

    #[test]
    fn coords_text_of_without_location_or_unknown_id_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let reg = Registry::default();
        let zero_id = register_gps_sample(dir.path(), &reg, "zero");
        assert_eq!(coords_text_of(&reg, zero_id), Err(FsError::NotFound));
        assert_eq!(coords_text_of(&reg, 999_999), Err(FsError::NotFound));
    }

    #[test]
    fn ai_prompt_of_reads_the_file_again() {
        let dir = tempfile::tempdir().unwrap();
        let reg = Registry::default();
        let ai = dir.path().join("ai.png");
        std::fs::write(
            &ai,
            crate::catalog::details::testimg::png_with_chunk(
                2,
                2,
                b"tEXt",
                b"parameters\0a cat\nNegative prompt: bad\nSteps: 20",
            ),
        )
        .unwrap();
        let id = reg.register(&ai).0;
        assert_eq!(ai_prompt_of(&reg, id).unwrap(), "a cat");
        let plain_id = register_gps_sample(dir.path(), &reg, "zero");
        assert_eq!(ai_prompt_of(&reg, plain_id), Err(FsError::NotFound));
        assert_eq!(ai_prompt_of(&reg, 999_999), Err(FsError::NotFound));
    }

    #[test]
    fn maps_url_of_is_built_only_from_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let reg = Registry::default();
        let sw_id = register_gps_sample(dir.path(), &reg, "south-west");
        let zero_id = register_gps_sample(dir.path(), &reg, "zero");
        assert_eq!(
            maps_url_of(&reg, sw_id).as_deref(),
            Some("maps://?ll=-33.85690,-70.67000&q=-33.85690,-70.67000")
        );
        assert_eq!(maps_url_of(&reg, zero_id), None);
        assert_eq!(maps_url_of(&reg, 999_999), None);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn open_in_maps_is_an_error_off_macos() {
        assert!(open_in_maps_of(&Registry::default(), 1).is_err());
    }

    #[cfg(not(windows))]
    #[test]
    fn codec_help_is_an_error_off_windows() {
        assert!(open_codec_help(CodecKind::Heif).is_err());
        assert!(open_codec_help(CodecKind::Avif).is_err());
    }

    #[test]
    fn copy_image_decoder_panic_is_other() {
        fn boom(
            _: &[u8],
            _: glance_syscodec::Kind,
            _: u64,
            _: Option<u32>,
        ) -> Result<glance_syscodec::Image, glance_syscodec::CodecError> {
            panic!("替身 panic");
        }
        let decoder = Decoder {
            sys: boom,
            ..crate::decode::no_codec_decoder()
        };
        let dir = tempfile::tempdir().unwrap();
        let registry = Registry::default();
        let p = dir.path().join("x.heic");
        let mut b = glance_imaging::heif::testkit::ftyp(b"heic", &[*b"mif1", *b"heic"]);
        b.extend_from_slice(&[0; 64]);
        std::fs::write(&p, b).unwrap();
        let id = registry.register(&p);
        assert_eq!(
            load_for_clipboard_with(&registry, id.0, &decoder).err(),
            Some(FsError::Other)
        );
    }

    #[test]
    fn copy_image_of_an_unregistered_id_is_not_found() {
        let registry = Registry::default();
        assert_eq!(
            load_for_clipboard(&registry, 999).err(),
            Some(FsError::NotFound)
        );
    }

    #[test]
    fn copy_image_reports_missing_garbage_and_oversized_files() {
        let dir = tempfile::tempdir().unwrap();
        let registry = Registry::default();
        let missing = registry.register(&dir.path().join("gone.png"));
        assert_eq!(
            load_for_clipboard(&registry, missing.0).err(),
            Some(FsError::NotFound)
        );

        let garbage = dir.path().join("garbage.png");
        std::fs::write(&garbage, b"not an image").unwrap();
        let garbage = registry.register(&garbage);
        assert_eq!(
            load_for_clipboard(&registry, garbage.0).err(),
            Some(FsError::Other)
        );

        // 只有文件头的 PNG：声称 20000 × 10000，超过上限，不会真去解码
        let huge = dir.path().join("huge.png");
        std::fs::write(&huge, png_header(20_000, 10_000)).unwrap();
        let huge = registry.register(&huge);
        assert_eq!(
            load_for_clipboard(&registry, huge.0).err(),
            Some(FsError::TooLarge)
        );
    }

    #[test]
    fn copy_image_decodes_a_real_file() {
        let dir = tempfile::tempdir().unwrap();
        let registry = Registry::default();
        let p = dir.path().join("small.png");
        let data = vec![7u8; 3 * 2 * 4];
        let png = glance_imaging::encode_png_lossless(
            glance_imaging::RgbaView {
                width: 3,
                height: 2,
                data: &data,
            },
            None,
        )
        .unwrap();
        std::fs::write(&p, png).unwrap();
        let id = registry.register(&p);
        let d = load_for_clipboard(&registry, id.0).unwrap();
        assert_eq!((d.width, d.height, d.rgba.len()), (3, 2, 24));
    }

    /// PNG 签名、IHDR 块和一个空的 IDAT 块：读得出尺寸，没有可解码的像素。
    fn png_header(w: u32, h: u32) -> Vec<u8> {
        let mut chunk = b"IHDR".to_vec();
        chunk.extend_from_slice(&w.to_be_bytes());
        chunk.extend_from_slice(&h.to_be_bytes());
        chunk.extend_from_slice(&[8, 6, 0, 0, 0]); // 8 位 RGBA
        let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        out.extend_from_slice(&13u32.to_be_bytes());
        out.extend_from_slice(&chunk);
        out.extend_from_slice(&crc32(&chunk).to_be_bytes());
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(b"IDAT");
        out.extend_from_slice(&crc32(b"IDAT").to_be_bytes());
        out
    }

    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = !0u32;
        for &b in bytes {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }
}
