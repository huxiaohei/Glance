//! 浏览器扩展与本机收件进程之间的消息帧与协议类型。

use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};

pub const PROTO: u32 = 2;
pub const PROTO_MIN: u32 = 1;
/// 扩展发来的单帧上限。
pub const MAX_FRAME: usize = 16 << 20;
/// 回给扩展的单条上限。
pub const MAX_REPLY: usize = 1 << 20;
/// 单张图片上限。
pub const MAX_IMAGE: u64 = 100 << 20;

#[derive(Debug)]
pub enum FrameError {
    TooLarge(u32),
    Io,
}

/// 读一帧：4 字节长度（本机字节序）加正文。干净的 EOF 返回 `Ok(None)`。
pub fn read_frame(r: &mut impl Read) -> Result<Option<Vec<u8>>, FrameError> {
    let mut head = [0u8; 4];
    let mut got = 0;
    while got < 4 {
        match r.read(&mut head[got..]) {
            Ok(0) if got == 0 => return Ok(None),
            Ok(0) => return Err(FrameError::Io),
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return Err(FrameError::Io),
        }
    }
    let n = u32::from_ne_bytes(head);
    if n as usize > MAX_FRAME {
        return Err(FrameError::TooLarge(n));
    }
    let mut buf = vec![0u8; n as usize];
    r.read_exact(&mut buf).map_err(|_| FrameError::Io)?;
    Ok(Some(buf))
}

/// 写一帧。超过 `MAX_REPLY` 返回 `InvalidData`，什么也不写。
pub fn write_frame(w: &mut impl Write, json: &[u8]) -> io::Result<()> {
    if json.len() > MAX_REPLY {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "reply too large",
        ));
    }
    let mut out = Vec::with_capacity(json.len() + 4);
    out.extend_from_slice(&(json.len() as u32).to_ne_bytes());
    out.extend_from_slice(json);
    w.write_all(&out)?;
    w.flush()
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Request {
    #[serde(rename_all = "camelCase")]
    Hello {
        id: String,
        v: u32,
        ext: String,
        browser: String,
        lang: String,
    },
    #[serde(rename_all = "camelCase")]
    Dirs {
        id: String,
        v: u32,
        lib: String,
        rel: String,
    },
    #[serde(rename_all = "camelCase")]
    Tree { id: String, v: u32, lib: String },
    #[serde(rename_all = "camelCase")]
    Reveal { id: String, v: u32, token: String },
    #[serde(rename_all = "camelCase")]
    Begin {
        id: String,
        v: u32,
        lib: Option<String>,
        rel: String,
        size: u64,
        image_url: String,
        page_url: String,
        title: String,
        tags: Vec<String>,
        group: String,
        #[serde(default)]
        shot: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Chunk { id: String, seq: u32, data: String },
    #[serde(rename_all = "camelCase")]
    End { id: String },
}

#[derive(Debug, PartialEq)]
pub enum ParseFail {
    Unknown { id: Option<String> },
    Bad { id: Option<String> },
}

const KNOWN: [&str; 7] = ["hello", "dirs", "tree", "reveal", "begin", "chunk", "end"];

pub fn parse_request(bytes: &[u8]) -> Result<Request, ParseFail> {
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|_| ParseFail::Bad { id: None })?;
    let id = value.get("id").and_then(|v| v.as_str()).map(str::to_owned);
    let ty = value.get("type").and_then(|v| v.as_str());
    match ty {
        Some(t) if KNOWN.contains(&t) => {
            serde_json::from_value(value).map_err(|_| ParseFail::Bad { id })
        }
        Some(_) => Err(ParseFail::Unknown { id }),
        None => Err(ParseFail::Bad { id }),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrCode {
    NoLibrary,
    LibraryOffline,
    LibraryReadOnly,
    BadTarget,
    TooLarge,
    Unsupported,
    Empty,
    WriteFailed,
    DiskFull,
    Denied,
    Version,
    QueueFailed,
    UnknownRequest,
    BadRequest,
    Sequence,
    RevealGone,
    RevealFailed,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LibBrief {
    pub uid: String,
    pub name: String,
    pub offline: bool,
}

pub fn reply_err(id: &str, code: ErrCode) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({ "id": id, "ok": false, "code": code }))
        .unwrap_or_default()
}

/// 成功应答：`body` 的字段并进顶层；`body` 里的 `id`、`ok` 不会覆盖。
pub fn reply_ok(id: &str, body: serde_json::Value) -> Vec<u8> {
    let mut m = match body {
        serde_json::Value::Object(m) => m,
        _ => serde_json::Map::new(),
    };
    m.insert("id".into(), id.into());
    m.insert("ok".into(), true.into());
    serde_json::to_vec(&m).unwrap_or_default()
}

pub fn negotiate(their_v: u32) -> Result<(), ErrCode> {
    if their_v < PROTO_MIN {
        Err(ErrCode::Version)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Cursor;

    #[test]
    fn frame_roundtrip() {
        let mut buf = Vec::new();
        write_frame(&mut buf, br#"{"a":1}"#).unwrap();
        let mut c = Cursor::new(buf);
        assert_eq!(read_frame(&mut c).unwrap().unwrap(), br#"{"a":1}"#);
        assert!(read_frame(&mut c).unwrap().is_none());
    }

    #[test]
    fn frame_too_large_rejected() {
        let n = (MAX_FRAME + 1) as u32;
        let mut c = Cursor::new(n.to_ne_bytes().to_vec());
        assert!(matches!(read_frame(&mut c), Err(FrameError::TooLarge(x)) if x == n));
    }

    #[test]
    fn frame_truncated_is_io() {
        let mut v = 10u32.to_ne_bytes().to_vec();
        v.extend_from_slice(b"abc");
        assert!(matches!(
            read_frame(&mut Cursor::new(v)),
            Err(FrameError::Io)
        ));
    }

    #[test]
    fn reply_over_limit_not_written() {
        let mut buf = Vec::new();
        let big = vec![b'x'; MAX_REPLY + 1];
        assert!(write_frame(&mut buf, &big).is_err());
        assert!(buf.is_empty());
    }

    #[test]
    fn parse_begin_camel_case() {
        let s = r#"{"type":"begin","id":"1","v":1,"lib":null,"rel":"","size":3,"imageUrl":"https://a/b.jpg","pageUrl":"https://a","title":"T","tags":["x"],"group":"g"}"#;
        match parse_request(s.as_bytes()).unwrap() {
            Request::Begin {
                shot,
                image_url,
                lib,
                ..
            } => {
                assert_eq!(shot, None);
                assert_eq!(image_url, "https://a/b.jpg");
                assert_eq!(lib, None);
            }
            _ => panic!("not begin"),
        }
    }

    #[test]
    fn parse_unknown_type() {
        assert!(matches!(
            parse_request(br#"{"type":"zzz","id":"7"}"#),
            Err(ParseFail::Unknown { id: Some(ref i) }) if i == "7"
        ));
        assert!(matches!(
            parse_request(b"not json"),
            Err(ParseFail::Bad { id: None })
        ));
    }

    #[test]
    fn reply_err_shape() {
        let v: serde_json::Value =
            serde_json::from_slice(&reply_err("3", ErrCode::LibraryReadOnly)).unwrap();
        assert_eq!(v, json!({"id":"3","ok":false,"code":"libraryReadOnly"}));
    }

    #[test]
    fn negotiate_rules() {
        assert_eq!(negotiate(0), Err(ErrCode::Version));
        assert_eq!(negotiate(1), Ok(()));
        assert_eq!(negotiate(2), Ok(()));
    }

    #[test]
    fn parse_tree_and_reveal() {
        assert_eq!(
            parse_request(br#"{"type":"tree","id":"1","v":2,"lib":"u"}"#).unwrap(),
            Request::Tree {
                id: "1".into(),
                v: 2,
                lib: "u".into()
            }
        );
        assert_eq!(
            parse_request(br#"{"type":"reveal","id":"2","v":2,"token":"abc"}"#).unwrap(),
            Request::Reveal {
                id: "2".into(),
                v: 2,
                token: "abc".into()
            }
        );
    }

    #[test]
    fn reveal_error_codes_serialize() {
        let v: serde_json::Value =
            serde_json::from_slice(&reply_err("1", ErrCode::RevealGone)).unwrap();
        assert_eq!(v["code"], "revealGone");
        let v: serde_json::Value =
            serde_json::from_slice(&reply_err("1", ErrCode::RevealFailed)).unwrap();
        assert_eq!(v["code"], "revealFailed");
    }

    #[test]
    fn proto_is_2_min_1() {
        assert_eq!((PROTO, PROTO_MIN), (2, 1));
    }
}
