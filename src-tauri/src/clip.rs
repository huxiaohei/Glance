//! 读剪贴板：文件列表优先，其次位图。读取经 `ClipSource` 注入，测试用 `FakeClip`。

use std::path::PathBuf;

#[derive(Debug, PartialEq)]
pub struct ClipImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, PartialEq)]
pub enum ClipContent {
    Files(Vec<PathBuf>),
    Image(ClipImage),
    Empty,
}

/// 剪贴板里有图但读不出。
#[derive(Debug, PartialEq)]
pub struct Unreadable;

pub trait ClipSource {
    fn files(&mut self) -> Option<Vec<PathBuf>>;
    fn image(&mut self) -> Result<Option<ClipImage>, Unreadable>;
}

/// 先看文件列表（非空即 `Files`），否则看位图，否则 `Empty`。
pub fn read(src: &mut dyn ClipSource) -> Result<ClipContent, Unreadable> {
    if let Some(files) = src.files()
        && !files.is_empty()
    {
        return Ok(ClipContent::Files(files));
    }
    Ok(match src.image()? {
        Some(img) => ClipContent::Image(img),
        None => ClipContent::Empty,
    })
}

pub struct SystemClip(arboard::Clipboard);

impl SystemClip {
    pub fn open() -> Option<Self> {
        arboard::Clipboard::new().ok().map(Self)
    }
}

impl ClipSource for SystemClip {
    fn files(&mut self) -> Option<Vec<PathBuf>> {
        self.0.get().file_list().ok()
    }

    fn image(&mut self) -> Result<Option<ClipImage>, Unreadable> {
        match self.0.get_image() {
            Ok(img) => {
                let width = u32::try_from(img.width).map_err(|_| Unreadable)?;
                let height = u32::try_from(img.height).map_err(|_| Unreadable)?;
                Ok(Some(ClipImage {
                    width,
                    height,
                    rgba: img.bytes.into_owned(),
                }))
            }
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(_) => Err(Unreadable),
        }
    }
}

#[cfg(test)]
pub(crate) struct FakeClip {
    pub files: Option<Vec<PathBuf>>,
    pub image: Result<Option<ClipImage>, Unreadable>,
}

#[cfg(test)]
impl ClipSource for FakeClip {
    fn files(&mut self) -> Option<Vec<PathBuf>> {
        self.files.clone()
    }
    fn image(&mut self) -> Result<Option<ClipImage>, Unreadable> {
        match &self.image {
            Ok(Some(i)) => Ok(Some(ClipImage {
                width: i.width,
                height: i.height,
                rgba: i.rgba.clone(),
            })),
            Ok(None) => Ok(None),
            Err(_) => Err(Unreadable),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn img() -> ClipImage {
        ClipImage {
            width: 2,
            height: 1,
            rgba: vec![1, 2, 3, 4, 5, 6, 7, 8],
        }
    }
    fn paths() -> Vec<PathBuf> {
        vec![PathBuf::from("/a/b.png"), PathBuf::from("/a/c.jpg")]
    }

    #[test]
    fn files_win_over_image() {
        let mut c = FakeClip {
            files: Some(paths()),
            image: Ok(Some(img())),
        };
        assert_eq!(read(&mut c), Ok(ClipContent::Files(paths())));
    }

    #[test]
    fn empty_file_list_falls_to_image() {
        let mut c = FakeClip {
            files: Some(vec![]),
            image: Ok(Some(img())),
        };
        assert_eq!(read(&mut c), Ok(ClipContent::Image(img())));
    }

    #[test]
    fn image_only() {
        let mut c = FakeClip {
            files: None,
            image: Ok(Some(img())),
        };
        match read(&mut c) {
            Ok(ClipContent::Image(i)) => {
                assert_eq!((i.width, i.height), (2, 1));
                assert_eq!(i.rgba, vec![1, 2, 3, 4, 5, 6, 7, 8]);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn nothing_is_empty() {
        let mut c = FakeClip {
            files: None,
            image: Ok(None),
        };
        assert_eq!(read(&mut c), Ok(ClipContent::Empty));
    }

    #[test]
    fn unreadable_image_is_an_error() {
        let mut c = FakeClip {
            files: None,
            image: Err(Unreadable),
        };
        assert_eq!(read(&mut c), Err(Unreadable));
    }

    #[test]
    fn unreadable_image_is_not_consulted_when_files_exist() {
        let mut c = FakeClip {
            files: Some(paths()),
            image: Err(Unreadable),
        };
        assert_eq!(read(&mut c), Ok(ClipContent::Files(paths())));
    }

    /// 会改写系统剪贴板，只在手动时运行。
    #[test]
    #[ignore = "会改写系统剪贴板"]
    fn system_clip_roundtrip() {
        let data = arboard::ImageData {
            width: 2,
            height: 2,
            bytes: std::borrow::Cow::Owned(vec![255u8; 16]),
        };
        arboard::Clipboard::new().unwrap().set_image(data).unwrap();
        let mut sys = SystemClip::open().unwrap();
        let got = sys.image().unwrap().unwrap();
        assert_eq!((got.width, got.height), (2, 2));
        assert_eq!(got.rgba.len(), 16);
    }
}
