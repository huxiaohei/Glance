//! 读图片文件的唯一入口：PSD 只读文件头到合成图，跳过图层段；其余整读。
//! 之后的字节交给 `decode.rs`。调用方不得是主线程。

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use glance_imaging::psd;

/// 读出的图片字节与磁盘上的文件长度（PSD 的 `bytes` 是精简后的，比 `file_len` 短）。
#[derive(Debug)]
pub struct ImageBytes {
    pub bytes: Vec<u8>,
    pub file_len: u64,
}

/// 读出一张图的字节。开头是 `8BPS`（PSD）→ `psd::slim`（去掉图层与蒙版段，结果仍是合法 PSD）；
/// 其余原样整读。`slim` 的错误一律映射成 `InvalidData`。长度与字节取自同一个打开的句柄。
pub fn read_image(path: &Path) -> io::Result<ImageBytes> {
    let mut file = File::open(path)?;
    let file_len = file.metadata()?.len();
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
        file.seek(SeekFrom::Start(0))?;
        let bytes = psd::slim(&mut BufReader::new(file), file_len)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        return Ok(ImageBytes { bytes, file_len });
    }
    let mut bytes = Vec::with_capacity(file_len.min(1 << 30) as usize);
    bytes.extend_from_slice(&magic[..got]);
    file.read_to_end(&mut bytes)?;
    Ok(ImageBytes { bytes, file_len })
}

/// 只读文件开头至多 `max` 字节（建索引的元数据阶段用）；`file_len` 是文件真实长度。
/// PSD 的文件头之后紧跟颜色表与资源段，可能很长，仍走 [`read_image`]（精简后读合成图之前的部分）。
pub(crate) fn read_head(path: &Path, max: usize) -> io::Result<ImageBytes> {
    let mut file = File::open(path)?;
    let file_len = file.metadata()?.len();
    let mut bytes = Vec::with_capacity((file_len.min(max as u64)) as usize);
    (&mut file).take(max as u64).read_to_end(&mut bytes)?;
    if bytes.starts_with(b"8BPS") {
        return read_image(path);
    }
    Ok(ImageBytes { bytes, file_len })
}

#[cfg(test)]
mod tests {
    #[test]
    fn read_head_caps_bytes_but_reports_real_length() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.bin");
        std::fs::write(&p, vec![7u8; 1000]).unwrap();
        let r = super::read_head(&p, 100).unwrap();
        assert_eq!((r.bytes.len(), r.file_len), (100, 1000));
        let r = super::read_head(&p, 5000).unwrap();
        assert_eq!((r.bytes.len(), r.file_len), (1000, 1000));
    }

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
        let got = read_image(&file).unwrap();
        assert_eq!(got.file_len, bytes.len() as u64);
        let slim = got.bytes;
        assert!((slim.len() as u64) < bytes.len() as u64);
        let d = glance_imaging::decode_rgba(&slim, u64::MAX).unwrap();
        assert_eq!((d.width, d.height), (w, h));

        let png = dir.path().join("b.png");
        std::fs::write(&png, b"\x89PNG-whole-file").unwrap();
        assert_eq!(read_image(&png).unwrap().bytes, b"\x89PNG-whole-file");
        let tiny = dir.path().join("c.bin");
        std::fs::write(&tiny, b"ab").unwrap();
        let t = read_image(&tiny).unwrap();
        assert_eq!((t.bytes.as_slice(), t.file_len), (&b"ab"[..], 2));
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
