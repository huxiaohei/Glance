//! 读图片文件的唯一入口：PSD 只读文件头到合成图，跳过图层段；其余整读。
//! 之后的字节交给 `decode.rs`。调用方不得是主线程。

use std::fs::File;
use std::io::{self, BufReader, Read};
use std::path::Path;

use glance_imaging::psd;

/// 读出一张图的字节。开头是 `8BPS`（PSD）→ `psd::slim`（去掉图层与蒙版段，结果仍是合法 PSD）；
/// 其余原样整读。`slim` 的错误一律映射成 `InvalidData`。
pub fn read_image(path: &Path) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let mut magic = [0u8; 4];
    let mut got = 0;
    while got < magic.len() {
        let n = file.read(&mut magic[got..])?;
        if n == 0 {
            break;
        }
        got += n;
    }
    if got == 4 && &magic == b"8BPS" {
        let mut reader = BufReader::new(File::open(path)?);
        return psd::slim(&mut reader, len)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()));
    }
    let mut bytes = Vec::with_capacity(len.min(1 << 30) as usize);
    bytes.extend_from_slice(&magic[..got]);
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glance_imaging::psd::PsdMode;
    use glance_imaging::testkit::{PsdSpec, psd};

    #[test]
    fn reads_psd_slim_and_others_whole() {
        let dir = tempfile::tempdir().unwrap();
        let (w, h) = (4u32, 3u32);
        let pixels: Vec<u8> = (0..3 * w * h).map(|i| i as u8).collect();
        let bytes = psd(PsdSpec {
            w,
            h,
            mode: PsdMode::Rgb,
            depth: 8,
            channels: 3,
            rle: false,
            merged: true,
            transparent: false,
            icc: None,
            layer_bytes: 1 << 20,
            pixels,
        });
        let file = dir.path().join("a.psd");
        std::fs::write(&file, &bytes).unwrap();
        let slim = read_image(&file).unwrap();
        assert!((slim.len() as u64) < bytes.len() as u64);
        let d = glance_imaging::decode_rgba(&slim, u64::MAX).unwrap();
        assert_eq!((d.width, d.height), (w, h));

        let png = dir.path().join("b.png");
        std::fs::write(&png, b"\x89PNG-whole-file").unwrap();
        assert_eq!(read_image(&png).unwrap(), b"\x89PNG-whole-file");
        let tiny = dir.path().join("c.bin");
        std::fs::write(&tiny, b"ab").unwrap();
        assert_eq!(read_image(&tiny).unwrap(), b"ab");
    }

    #[test]
    fn missing_file_is_err() {
        let dir = tempfile::tempdir().unwrap();
        let e = read_image(&dir.path().join("nope.psd")).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn broken_psd_is_invalid_data() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("x.psd");
        std::fs::write(&file, b"8BPS\x00\x01junk").unwrap();
        let e = read_image(&file).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidData);
    }
}
