//! 收件模式：浏览器经本机通道启动 Glance（参数是 `chrome-extension://<id>/`）时，
//! 在 Tauri 起来之前接管，经标准输入输出收图写盘，并给运行中的 Glance 留待登记记录。
//!
//! 一个连接同一时刻只有一张在途（`begin` → `chunk…` → `end`）；在途字节只在内存里，
//! `end` 收齐并认出格式之后才写盘，断开或超时直接丢弃，不留半截文件。

use super::b64;
use super::content::prepare;
use super::dedup::ContentIndex;
use super::ids::allowed_origins;
use super::naming::{file_stem, screenshot_name};
use super::proto::*;
use super::queue::{
    Heartbeat, QueueRecord, RecordKind, sanitize_source, sanitize_tags, write_heartbeat,
    write_record,
};
use super::target::{Target, collect_target, inbox_name, list_dirs, list_tree, load_list};
use crate::fileops::edit_save::{WriteOutcome, write_new};
use crate::fileops::fsx::FsError;
use crate::library::list::ListFile;
use crate::library::recover::hash_bytes;
use crate::library::state::lib_name;
use serde_json::json;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

const EXTENSION_SCHEME: &str = "chrome-extension://";
const IDLE: Duration = Duration::from_secs(60);
const PIECE: Duration = Duration::from_secs(120);
/// 心跳里扩展自报的版本与浏览器名，截短存。
const MAX_HELLO_FIELD: usize = 64;

pub struct HostCtx {
    pub config_dir: PathBuf,
    pub idle: Duration,
    pub piece: Duration,
}

/// 参数里第一个 `chrome-extension://` 开头的项（Windows 上 Chrome 另给的 `--parent-window=N` 不管）。
pub fn origin_arg(args: &[String]) -> Option<&str> {
    args.iter()
        .map(String::as_str)
        .find(|a| a.starts_with(EXTENSION_SCHEME))
}

/// 参数里有扩展来源时接管并返回退出码；否则返回 `None`，照常启动 Glance。
pub fn detect_and_run() -> Option<i32> {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let origin = origin_arg(&args)?.to_string();
    let Some(config_dir) = super::env::config_dir() else {
        return Some(2);
    };
    let ctx = HostCtx {
        config_dir,
        idle: IDLE,
        piece: PIECE,
    };
    Some(run_host(&origin, std::io::stdin(), std::io::stdout(), ctx))
}

/// 来源不在白名单返回 1（什么也不读、不写）；输入结束、超时或写不出应答返回 0。
pub fn run_host<R: Read + Send + 'static, W: Write>(
    origin: &str,
    input: R,
    mut output: W,
    ctx: HostCtx,
) -> i32 {
    if !allowed_origins().iter().any(|o| o == origin) {
        return 1;
    }
    // 读帧放在单独线程，主循环才能按超时退出；只缓冲一帧，免得浏览器发得快时内存涨。
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut input = input;
        loop {
            let frame = read_frame(&mut input);
            let more = matches!(frame, Ok(Some(_)));
            if tx.send(frame).is_err() || !more {
                break;
            }
        }
    });
    let mut host = Host::new(ctx.config_dir);
    loop {
        let wait = if host.inflight.is_some() {
            ctx.piece
        } else {
            ctx.idle
        };
        // 超时、EOF、读错与超长帧都一样：丢掉在途字节，退出。
        let Ok(Ok(Some(frame))) = rx.recv_timeout(wait) else {
            return 0;
        };
        if let Some(reply) = host.handle(&frame)
            && write_frame(&mut output, &reply).is_err()
        {
            return 0;
        }
    }
}

struct InFlight {
    /// `begin` 时的目标；`end` 写盘前按 `lib`、`rel` 重新解析，须仍是同一个目录。
    target: Target,
    lib: Option<String>,
    rel: String,
    size: u64,
    image_url: String,
    page_url: String,
    title: String,
    tags: Vec<String>,
    group: String,
    shot: Option<String>,
    buf: Vec<u8>,
    next_seq: u32,
    /// 块出错后记下，`end` 时报；之后的块都忽略。
    failed: Option<ErrCode>,
}

struct Host {
    config_dir: PathBuf,
    zh: bool,
    inflight: Option<InFlight>,
    /// 按素材库根缓存，到连接结束。
    indexes: HashMap<PathBuf, ContentIndex>,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn short(s: &str) -> String {
    s.chars().take(MAX_HELLO_FIELD).collect()
}

/// 命中文件所在目录的位置：`"库名"` 或 `"库名 / a/b"`。
fn place_of(root: &Path, file: &Path) -> String {
    let name = lib_name(root);
    let rel: Vec<String> = file
        .parent()
        .and_then(|p| p.strip_prefix(root).ok())
        .map(|r| {
            r.components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    if rel.is_empty() {
        name
    } else {
        format!("{name} / {}", rel.join("/"))
    }
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn is_chunk(frame: &[u8]) -> bool {
    serde_json::from_slice::<serde_json::Value>(frame)
        .ok()
        .and_then(|v| v.get("type").and_then(|t| t.as_str()).map(|t| t == "chunk"))
        .unwrap_or(false)
}

/// 记录写不出时删掉本进程刚写的文件与新建的目录（深的在前），不能“有图没来源”。
/// 文件删不掉时往 `log` 写一行（只有文件名与错误，不带目录），留下孤儿文件的线索。
fn discard_written(out: &WriteOutcome, log: &mut impl Write) {
    if let Err(e) = std::fs::remove_file(&out.path) {
        let _ = writeln!(
            log,
            "glance collector: could not remove {} after queue failure: {e}",
            file_name(&out.path)
        );
    }
    for d in &out.new_dirs {
        let _ = std::fs::remove_dir(d);
    }
}

fn fs_code(e: FsError) -> ErrCode {
    match e {
        FsError::DiskFull => ErrCode::DiskFull,
        FsError::Denied => ErrCode::Denied,
        _ => ErrCode::WriteFailed,
    }
}

impl Host {
    fn new(config_dir: PathBuf) -> Self {
        let lang = crate::state::settings::SettingsState::load(&config_dir)
            .get()
            .language;
        Self {
            zh: crate::library::lang_is_zh(lang),
            config_dir,
            inflight: None,
            indexes: HashMap::new(),
        }
    }

    fn handle(&mut self, frame: &[u8]) -> Option<Vec<u8>> {
        let req = match parse_request(frame) {
            Ok(r) => r,
            Err(ParseFail::Unknown { id }) => {
                return Some(reply_err(&id.unwrap_or_default(), ErrCode::UnknownRequest));
            }
            Err(ParseFail::Bad { id }) => {
                // 坏的块不应答（块本来就没有应答），记在在途上，`end` 时报。
                if is_chunk(frame) {
                    self.fail_inflight(ErrCode::BadRequest);
                    return None;
                }
                return Some(reply_err(&id.unwrap_or_default(), ErrCode::BadRequest));
            }
        };
        match req {
            Request::Hello {
                id,
                v,
                ext,
                browser,
                ..
            } => Some(self.reply(&id, v, |h| Ok(h.hello(v, &ext, &browser)))),
            Request::Dirs { id, v, lib, rel } => Some(self.reply(&id, v, |h| {
                let list = load_list(&h.config_dir)?;
                let t = collect_target(&list, h.zh, Some(&lib), &rel)?;
                Ok(json!({ "dirs": list_dirs(&t.dir) }))
            })),
            Request::Tree { id, v, lib } => Some(self.reply(&id, v, |h| {
                let list = load_list(&h.config_dir)?;
                let t = collect_target(&list, h.zh, Some(&lib), "")?;
                let tree = list_tree(&t.lib_root);
                Ok(json!({ "dirs": tree.dirs, "truncated": tree.truncated }))
            })),
            Request::Reveal { id, v, token } => Some(self.reply(&id, v, |h| h.reveal(&token))),
            Request::Begin {
                id,
                v,
                lib,
                rel,
                size,
                image_url,
                page_url,
                title,
                tags,
                group,
                shot,
            } => Some(self.reply(&id, v, |h| {
                if size > MAX_IMAGE {
                    return Err(ErrCode::TooLarge);
                }
                if h.inflight.is_some() {
                    return Err(ErrCode::Sequence);
                }
                if shot
                    .as_deref()
                    .is_some_and(|s| screenshot_name(s).is_none())
                {
                    return Err(ErrCode::BadRequest);
                }
                let list = load_list(&h.config_dir)?;
                let target = collect_target(&list, h.zh, lib.as_deref(), &rel)?;
                h.inflight = Some(InFlight {
                    target,
                    lib,
                    rel,
                    size,
                    image_url,
                    page_url,
                    title,
                    tags,
                    group,
                    shot,
                    buf: Vec::new(),
                    next_seq: 0,
                    failed: None,
                });
                Ok(json!({}))
            })),
            Request::Chunk { seq, data, .. } => {
                self.chunk(seq, &data);
                None
            }
            Request::End { id } => {
                let r = match self.inflight.take() {
                    None => Err(ErrCode::Sequence),
                    Some(f) => self.finish(f),
                };
                Some(match r {
                    Ok(body) => reply_ok(&id, body),
                    Err(code) => reply_err(&id, code),
                })
            }
        }
    }

    fn reply(
        &mut self,
        id: &str,
        v: u32,
        f: impl FnOnce(&mut Self) -> Result<serde_json::Value, ErrCode>,
    ) -> Vec<u8> {
        match negotiate(v).and_then(|_| f(self)) {
            Ok(body) => reply_ok(id, body),
            Err(code) => reply_err(id, code),
        }
    }

    /// 令牌换路径：查不到、文件没了、或不在任何素材库里都按“已失效”答；交给 Glance 失败才是 `RevealFailed`。
    fn reveal(&self, token: &str) -> Result<serde_json::Value, ErrCode> {
        let path =
            super::reveal::resolve(&self.config_dir, token, now_ms()).ok_or(ErrCode::RevealGone)?;
        let list = load_list(&self.config_dir)?;
        let inside = list
            .libraries
            .iter()
            .any(|e| crate::library::paths::contains(Path::new(&e.path), &path));
        if !inside || !path.is_file() {
            return Err(ErrCode::RevealGone);
        }
        super::launch::open_in_glance(&path).map_err(|_| ErrCode::RevealFailed)?;
        Ok(json!({}))
    }

    fn hello(&self, v: u32, ext: &str, browser: &str) -> serde_json::Value {
        // 没有素材库或清单读不出都按“没有素材库”答，扩展据此引导用户。
        let list = load_list(&self.config_dir).unwrap_or_else(|_| ListFile::default());
        let libs: Vec<LibBrief> = list
            .libraries
            .iter()
            .map(|e| {
                let root = Path::new(&e.path);
                LibBrief {
                    uid: e.uid.clone(),
                    name: lib_name(root),
                    offline: !root.is_dir(),
                }
            })
            .collect();
        let default = list
            .default
            .as_ref()
            .filter(|d| list.libraries.iter().any(|e| &e.uid == *d));
        let _ = write_heartbeat(
            &self.config_dir,
            &Heartbeat {
                last_seen_ms: now_ms(),
                ext: short(ext),
                proto: v,
                browser: short(browser),
            },
        );
        json!({
            "v": PROTO,
            "min": PROTO_MIN,
            "app": env!("CARGO_PKG_VERSION"),
            "libs": libs,
            "default": default,
            "inbox": inbox_name(&list, self.zh),
        })
    }

    fn chunk(&mut self, seq: u32, data: &str) {
        let Some(f) = self.inflight.as_mut() else {
            return;
        };
        if f.failed.is_some() {
            return;
        }
        let err = if seq != f.next_seq {
            Some(ErrCode::Sequence)
        } else {
            match b64::decode(data) {
                None => Some(ErrCode::BadRequest),
                Some(d) if (f.buf.len() + d.len()) as u64 > f.size => Some(ErrCode::TooLarge),
                Some(d) => {
                    f.buf.extend_from_slice(&d);
                    f.next_seq += 1;
                    None
                }
            }
        };
        if let Some(code) = err {
            self.fail_inflight(code);
        }
    }

    fn fail_inflight(&mut self, code: ErrCode) {
        if let Some(f) = self.inflight.as_mut()
            && f.failed.is_none()
        {
            f.failed = Some(code);
            f.buf = Vec::new();
        }
    }

    /// 写盘前重读清单：素材库可能在传输期间被移除、换了路径、离线或变成只读。
    fn recheck(&self, f: &InFlight) -> Result<(), ErrCode> {
        let list = load_list(&self.config_dir)?;
        let now = collect_target(&list, self.zh, f.lib.as_deref(), &f.rel)?;
        if now.dir != f.target.dir || now.lib_uid != f.target.lib_uid {
            return Err(ErrCode::BadTarget);
        }
        Ok(())
    }

    fn finish(&mut self, f: InFlight) -> Result<serde_json::Value, ErrCode> {
        if let Some(code) = f.failed {
            return Err(code);
        }
        if f.buf.len() as u64 != f.size {
            return Err(ErrCode::BadRequest);
        }
        self.recheck(&f)?;
        let (bytes, ext) = prepare(f.buf)?;
        let size = bytes.len() as u64;
        let ms = now_ms();
        let record = |kind, path: PathBuf| QueueRecord {
            v: 1,
            kind,
            path,
            lib: f.target.lib_uid.clone(),
            group: f.group.clone(),
            source: sanitize_source(&f.page_url, &f.title, &f.image_url, ms),
            tags: sanitize_tags(f.tags.clone()),
            ms,
        };
        let root = f.target.lib_root.clone();
        let index = self
            .indexes
            .entry(root.clone())
            .or_insert_with(|| ContentIndex::new(root.clone()));
        if let Some(hit) = index.find(size, &hash_bytes(&bytes)) {
            write_record(&self.config_dir, &record(RecordKind::Existing, hit.clone()))
                .map_err(|_| ErrCode::QueueFailed)?;
            let reveal = crate::collect::reveal::issue(&self.config_dir, &hit, ms).ok();
            let mut reply = json!({
                "status": "exists",
                "name": file_name(&hit),
                "place": place_of(&root, &hit),
            });
            with_reveal(&mut reply, reveal);
            return Ok(reply);
        }
        let name = match f.shot.as_deref().and_then(screenshot_name) {
            // 截图一般是 PNG；内容不是时扩展名仍跟内容走。
            Some(n) => format!("{}.{ext}", n.trim_end_matches(".png")),
            None => format!("{}.{ext}", file_stem(&f.image_url, &f.title)),
        };
        let out = write_new(&f.target.dir, &name, &bytes).map_err(fs_code)?;
        if write_record(&self.config_dir, &record(RecordKind::New, out.path.clone())).is_err() {
            discard_written(&out, &mut std::io::stderr());
            return Err(ErrCode::QueueFailed);
        }
        index.add(out.path.clone(), size);
        let reveal = crate::collect::reveal::issue(&self.config_dir, &out.path, ms).ok();
        let mut reply = json!({
            "status": "saved",
            "name": file_name(&out.path),
            "place": f.target.place,
        });
        with_reveal(&mut reply, reveal);
        Ok(reply)
    }
}

/// 令牌签发失败不影响收图结果，只是应答不带 `reveal`。
fn with_reveal(reply: &mut serde_json::Value, token: Option<String>) {
    if let Some(t) = token {
        reply["reveal"] = json!(t);
    }
}

#[cfg(test)]
mod detect_tests {
    use super::origin_arg;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn no_extension_arg_is_none() {
        assert_eq!(origin_arg(&s(&[])), None);
        assert_eq!(origin_arg(&s(&["/Users/a/b.png"])), None);
        assert_eq!(
            origin_arg(&s(&["-psn_0_123", "x://chrome-extension://"])),
            None
        );
    }

    #[test]
    fn extension_arg_found_and_parent_window_ignored() {
        let a = s(&["chrome-extension://abc/", "--parent-window=0"]);
        assert_eq!(origin_arg(&a), Some("chrome-extension://abc/"));
        let a = s(&["--parent-window=7", "chrome-extension://abc/"]);
        assert_eq!(origin_arg(&a), Some("chrome-extension://abc/"));
    }
}

// 用开发 ID 当来源，只有调试构建放行。
#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;
    use crate::collect::ids::DEV_ID;
    use crate::collect::queue::{QUEUE_DIR, RecordKind, read_all};
    use crate::library::list::{ListEntry, ListFile, save};
    use serde_json::{Value, json};
    use std::fs;
    use std::io::{Cursor, PipeReader, PipeWriter};
    use std::path::Path;
    use std::thread::JoinHandle;

    const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    fn b64(data: &[u8]) -> String {
        let mut s = String::new();
        for c in data.chunks(3) {
            let n = (c[0] as u32) << 16
                | (*c.get(1).unwrap_or(&0) as u32) << 8
                | *c.get(2).unwrap_or(&0) as u32;
            for k in 0..4 {
                if k <= c.len() {
                    s.push(B64[(n >> (18 - 6 * k)) as usize & 63] as char);
                } else {
                    s.push('=');
                }
            }
        }
        s
    }

    fn origin() -> String {
        format!("chrome-extension://{DEV_ID}/")
    }

    fn jpeg(tag: u8) -> Vec<u8> {
        let mut v = vec![0xff, 0xd8, 0xff, 0xe0];
        v.extend((0..300u32).map(|i| (i as u8) ^ tag));
        v
    }

    fn png(tag: u8) -> Vec<u8> {
        let mut v = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        v.extend((0..100u32).map(|i| (i as u8) ^ tag));
        v
    }

    fn webp() -> Vec<u8> {
        let mut v = b"RIFF\x20\x00\x00\x00WEBPVP8 ".to_vec();
        v.extend([7u8; 40]);
        v
    }

    struct Env {
        _t: tempfile::TempDir,
        cfg: PathBuf,
        lib: PathBuf,
    }

    /// 配置目录里登记一个素材库（默认库、界面中文）。
    fn env() -> Env {
        let t = tempfile::tempdir().unwrap();
        let cfg = t.path().join("cfg");
        let lib = t.path().join("库名");
        fs::create_dir_all(&cfg).unwrap();
        fs::create_dir_all(&lib).unwrap();
        fs::write(cfg.join("settings.json"), r#"{"language":"zh-CN"}"#).unwrap();
        save(
            &cfg,
            &ListFile {
                libraries: vec![ListEntry {
                    path: lib.to_string_lossy().into_owned(),
                    uid: "u1".into(),
                    count: None,
                    ..Default::default()
                }],
                default: Some("u1".into()),
                inbox: String::new(),
                inbox_card: None,
            },
        )
        .unwrap();
        Env { _t: t, cfg, lib }
    }

    fn bare_env() -> Env {
        let t = tempfile::tempdir().unwrap();
        let cfg = t.path().join("cfg");
        fs::create_dir_all(&cfg).unwrap();
        let lib = t.path().join("none");
        Env { _t: t, cfg, lib }
    }

    struct Conn {
        tx: Option<PipeWriter>,
        rx: PipeReader,
        h: JoinHandle<i32>,
    }

    impl Conn {
        fn open(cfg: &Path, piece: Duration) -> Conn {
            let (in_r, in_w) = std::io::pipe().unwrap();
            let (out_r, out_w) = std::io::pipe().unwrap();
            let ctx = HostCtx {
                config_dir: cfg.to_path_buf(),
                idle: Duration::from_secs(10),
                piece,
            };
            let h = std::thread::spawn(move || run_host(&origin(), in_r, out_w, ctx));
            Conn {
                tx: Some(in_w),
                rx: out_r,
                h,
            }
        }
        fn new(cfg: &Path) -> Conn {
            Self::open(cfg, Duration::from_secs(10))
        }
        fn send(&mut self, v: Value) {
            let bytes = serde_json::to_vec(&v).unwrap();
            let w = self.tx.as_mut().unwrap();
            w.write_all(&(bytes.len() as u32).to_ne_bytes()).unwrap();
            w.write_all(&bytes).unwrap();
        }
        fn recv(&mut self) -> Value {
            let f = read_frame(&mut self.rx).unwrap().expect("host closed");
            serde_json::from_slice(&f).unwrap()
        }
        fn close(mut self) -> i32 {
            drop(self.tx.take());
            self.h.join().unwrap()
        }
        fn hello(&mut self) -> Value {
            self.send(json!({"type":"hello","id":"h","v":1,"ext":"0.1.0","browser":"chrome","lang":"zh-CN"}));
            self.recv()
        }
        fn begin(&mut self, extra: Value) -> Value {
            let mut b = json!({
                "type":"begin","id":"b","v":1,"lib":null,"rel":"","size":0,
                "imageUrl":"https://cdn.x.com/a/cyber_ronin_03.jpg?w=200",
                "pageUrl":"https://x.com/p","title":"T","tags":["角色"],"group":"g1"
            });
            for (k, v) in extra.as_object().unwrap() {
                b[k] = v.clone();
            }
            self.send(b);
            self.recv()
        }
        fn chunk(&mut self, seq: u32, data: &[u8]) {
            self.send(json!({"type":"chunk","id":"c","seq":seq,"data":b64(data)}));
        }
        fn end(&mut self) -> Value {
            self.send(json!({"type":"end","id":"e"}));
            self.recv()
        }
        /// 整张收：begin、按 `parts` 块发、end。
        fn put(&mut self, bytes: &[u8], parts: usize, extra: Value) -> Value {
            let mut extra = extra;
            extra["size"] = json!(bytes.len());
            let r = self.begin(extra);
            assert_eq!(r["ok"], true, "{r}");
            let step = bytes.len().div_ceil(parts.max(1)).max(1);
            for (i, c) in bytes.chunks(step).enumerate() {
                self.chunk(i as u32, c);
            }
            self.end()
        }
    }

    fn names(dir: &Path) -> Vec<String> {
        let Ok(rd) = fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut v: Vec<String> = rd
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    fn all_names(dir: &Path) -> Vec<String> {
        walkdir::WalkDir::new(dir)
            .into_iter()
            .flatten()
            .map(|e| e.path().to_string_lossy().into_owned())
            .collect()
    }

    fn assert_nothing_left(e: &Env) {
        let inbox = e.lib.join("收集箱");
        assert!(names(&inbox).is_empty(), "{:?}", names(&inbox));
        assert!(
            all_names(&e.lib).iter().all(|n| !n.ends_with(".tmp")),
            "{:?}",
            all_names(&e.lib)
        );
        assert!(names(&e.cfg.join(QUEUE_DIR)).is_empty());
    }

    #[test]
    fn rejects_unknown_origin() {
        let e = env();
        let before = all_names(&e.cfg);
        let input = Cursor::new(b"\x02\x00\x00\x00{}".to_vec());
        let mut out = Vec::new();
        let ctx = HostCtx {
            config_dir: e.cfg.clone(),
            idle: Duration::from_secs(1),
            piece: Duration::from_secs(1),
        };
        let code = run_host(
            "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/",
            input,
            &mut out,
            ctx,
        );
        assert_eq!(code, 1);
        assert!(out.is_empty());
        assert_eq!(all_names(&e.cfg), before);
    }

    #[test]
    fn hello_without_library() {
        let e = bare_env();
        let mut c = Conn::new(&e.cfg);
        let r = c.hello();
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(r["id"], "h");
        assert_eq!(r["libs"], json!([]));
        assert_eq!(r["v"], 2);
        assert_eq!(r["min"], 1);
        assert_eq!(r["default"], Value::Null);
        assert_eq!(c.close(), 0);
        let hb = crate::collect::queue::read_heartbeat(&e.cfg).unwrap();
        assert_eq!(hb.proto, 1);
        assert_eq!(hb.ext, "0.1.0");
        assert_eq!(hb.browser, "chrome");
    }

    #[test]
    fn hello_lists_libraries() {
        let e = env();
        let mut c = Conn::new(&e.cfg);
        let r = c.hello();
        assert_eq!(
            r["libs"],
            json!([{"uid":"u1","name":"库名","offline":false}])
        );
        assert_eq!(r["default"], "u1");
        assert_eq!(r["inbox"], "收集箱");
        assert_eq!(r["app"], env!("CARGO_PKG_VERSION"));
        fs::remove_dir(&e.lib).unwrap();
        let r = c.hello();
        assert_eq!(r["libs"][0]["offline"], true);
        c.close();
    }

    #[test]
    fn hello_old_protocol() {
        let e = bare_env();
        let mut c = Conn::new(&e.cfg);
        c.send(json!({"type":"hello","id":"h","v":0,"ext":"0","browser":"edge","lang":"en"}));
        let r = c.recv();
        assert_eq!(r["ok"], false);
        assert_eq!(r["code"], "version");
        c.close();
    }

    #[test]
    fn dirs_lists_one_level() {
        let e = env();
        fs::create_dir_all(e.lib.join("角色/a")).unwrap();
        fs::create_dir_all(e.lib.join("场景")).unwrap();
        fs::create_dir_all(e.lib.join(".glance")).unwrap();
        let mut c = Conn::new(&e.cfg);
        c.send(json!({"type":"dirs","id":"d","v":1,"lib":"u1","rel":""}));
        let r = c.recv();
        assert_eq!(r["dirs"], json!(["场景", "角色"]), "{r}");
        c.send(json!({"type":"dirs","id":"d","v":1,"lib":"zz","rel":""}));
        assert_eq!(c.recv()["code"], "badTarget");
        c.close();
    }

    #[test]
    fn saves_and_queues() {
        let e = env();
        let data = jpeg(1);
        let mut c = Conn::new(&e.cfg);
        let r = c.put(&data, 2, json!({}));
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(r["id"], "e");
        assert_eq!(r["status"], "saved");
        assert_eq!(r["name"], "cyber_ronin_03.jpg");
        assert_eq!(r["place"], "库名 / 收集箱");
        assert_eq!(c.close(), 0);
        let f = e.lib.join("收集箱").join("cyber_ronin_03.jpg");
        assert_eq!(fs::read(&f).unwrap(), data);
        let recs = read_all(&e.cfg);
        assert_eq!(recs.len(), 1);
        let r = &recs[0].1;
        assert_eq!(r.kind, RecordKind::New);
        assert_eq!(r.path, f);
        assert_eq!(r.lib, "u1");
        assert_eq!(r.group, "g1");
        assert_eq!(r.source.page, "https://x.com/p");
        assert_eq!(
            r.source.image,
            "https://cdn.x.com/a/cyber_ronin_03.jpg?w=200"
        );
        assert_eq!(r.source.title, "T");
        assert_eq!(r.tags, vec!["角色".to_string()]);
    }

    #[test]
    fn finish_reply_carries_reveal_token() {
        let e = env();
        let data = jpeg(7);
        let mut c = Conn::new(&e.cfg);
        let r = c.put(&data, 1, json!({}));
        assert_eq!(r["status"], "saved", "{r}");
        let t = r["reveal"].as_str().expect("reveal").to_string();
        assert_eq!(t.len(), 32);
        assert!(
            t.bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        );
        let f = e.lib.join("收集箱").join("cyber_ronin_03.jpg");
        assert_eq!(
            crate::collect::reveal::resolve(&e.cfg, &t, now_ms()),
            Some(f)
        );
        assert!(!r.to_string().contains(&*e.lib.to_string_lossy()));
        // 已收过的图也带令牌，指向命中的已有文件。
        let r2 = c.put(&data, 1, json!({}));
        assert_eq!(r2["status"], "exists", "{r2}");
        let t2 = r2["reveal"].as_str().expect("reveal on exists");
        assert!(crate::collect::reveal::resolve(&e.cfg, t2, now_ms()).is_some());
        c.close();
    }

    #[test]
    fn saves_into_named_folder() {
        let e = env();
        let mut c = Conn::new(&e.cfg);
        let r = c.put(&jpeg(1), 1, json!({"lib":"u1","rel":"角色/新"}));
        assert_eq!(r["status"], "saved", "{r}");
        assert_eq!(r["place"], "库名 / 角色/新");
        c.close();
        assert!(e.lib.join("角色/新/cyber_ronin_03.jpg").is_file());
    }

    #[test]
    fn second_identical_is_exists() {
        let e = env();
        let data = jpeg(2);
        let mut c = Conn::new(&e.cfg);
        assert_eq!(c.put(&data, 1, json!({}))["status"], "saved");
        let r = c.put(&data, 3, json!({"imageUrl":"https://x.com/other.jpg"}));
        assert_eq!(r["status"], "exists", "{r}");
        assert_eq!(r["name"], "cyber_ronin_03.jpg");
        assert_eq!(r["place"], "库名 / 收集箱");
        c.close();
        assert_eq!(names(&e.lib.join("收集箱")), vec!["cyber_ronin_03.jpg"]);
        let recs = read_all(&e.cfg);
        assert_eq!(recs.len(), 2);
        assert_eq!(recs[1].1.kind, RecordKind::Existing);
        assert_eq!(recs[1].1.path, e.lib.join("收集箱/cyber_ronin_03.jpg"));
        assert_eq!(recs[1].1.source.image, "https://x.com/other.jpg");
    }

    #[test]
    fn existing_file_elsewhere_in_library_found() {
        let e = env();
        let data = jpeg(3);
        fs::create_dir_all(e.lib.join("旧/深")).unwrap();
        fs::write(e.lib.join("旧/深/old.jpg"), &data).unwrap();
        let mut c = Conn::new(&e.cfg);
        let r = c.put(&data, 1, json!({}));
        assert_eq!(r["status"], "exists", "{r}");
        assert_eq!(r["name"], "old.jpg");
        assert_eq!(r["place"], "库名 / 旧/深");
        c.close();
        assert!(!e.lib.join("收集箱").exists());
    }

    #[test]
    fn webp_named_jpg_saved_as_webp() {
        let e = env();
        let mut c = Conn::new(&e.cfg);
        let r = c.put(&webp(), 1, json!({"imageUrl":"https://x.com/i/a.jpg"}));
        assert_eq!(r["name"], "a.webp", "{r}");
        c.close();
        assert!(e.lib.join("收集箱/a.webp").is_file());
    }

    #[test]
    fn disconnect_mid_transfer_leaves_nothing() {
        let e = env();
        let data = jpeg(4);
        let mut c = Conn::new(&e.cfg);
        let r = c.begin(json!({"size": data.len()}));
        assert_eq!(r["ok"], true);
        c.chunk(0, &data[..100]);
        assert_eq!(c.close(), 0);
        assert_nothing_left(&e);
    }

    #[test]
    fn piece_timeout_leaves_nothing() {
        let e = env();
        let data = jpeg(5);
        let mut c = Conn::open(&e.cfg, Duration::from_millis(50));
        let r = c.begin(json!({"size": data.len()}));
        assert_eq!(r["ok"], true);
        // 不发块：进程应自行退出，输出随之关闭。
        assert!(read_frame(&mut c.rx).unwrap().is_none());
        assert_eq!(c.close(), 0);
        assert_nothing_left(&e);
    }

    #[test]
    fn oversize_rejected() {
        let e = env();
        let mut c = Conn::new(&e.cfg);
        let r = c.begin(json!({"size": MAX_IMAGE + 1}));
        assert_eq!(r["code"], "tooLarge", "{r}");
        // 声明 10 字节、实际发得更多
        let data = jpeg(6);
        assert_eq!(c.begin(json!({"size": 10}))["ok"], true);
        c.chunk(0, &data);
        let r = c.end();
        assert_eq!(r["code"], "tooLarge", "{r}");
        assert_nothing_left(&e);
        // 之后接着收下一张
        assert_eq!(c.put(&data, 2, json!({}))["status"], "saved");
        c.close();
    }

    #[test]
    fn length_mismatch_is_bad_request() {
        let e = env();
        let data = jpeg(7);
        let mut c = Conn::new(&e.cfg);
        assert_eq!(c.begin(json!({"size": data.len() + 5}))["ok"], true);
        c.chunk(0, &data);
        assert_eq!(c.end()["code"], "badRequest");
        c.send(json!({"type":"chunk","id":"c","seq":0,"data":"!!!!"}));
        assert_eq!(c.begin(json!({"size": 3}))["ok"], true);
        c.send(json!({"type":"chunk","id":"c","seq":0,"data":"Zm9v!"}));
        assert_eq!(c.end()["code"], "badRequest");
        c.close();
        assert_nothing_left(&e);
    }

    #[test]
    fn bad_seq_rejected() {
        let e = env();
        let data = jpeg(8);
        let mut c = Conn::new(&e.cfg);
        assert_eq!(c.begin(json!({"size": data.len()}))["ok"], true);
        c.chunk(1, &data);
        assert_eq!(c.end()["code"], "sequence");
        // begin 叠 begin、没有 begin 的 end
        assert_eq!(c.begin(json!({"size": data.len()}))["ok"], true);
        assert_eq!(c.begin(json!({"size": data.len()}))["code"], "sequence");
        c.chunk(0, &data);
        assert_eq!(c.end()["status"], "saved");
        assert_eq!(c.end()["code"], "sequence");
        c.close();
    }

    #[test]
    fn read_only_library_not_written() {
        let e = env();
        fs::create_dir_all(e.lib.join(".glance")).unwrap();
        fs::write(
            e.lib.join(".glance/annotations.json"),
            r#"{"format":99,"uid":"u1","items":{}}"#,
        )
        .unwrap();
        let mut c = Conn::new(&e.cfg);
        let r = c.begin(json!({"size": 10}));
        assert_eq!(r["code"], "libraryReadOnly", "{r}");
        c.close();
        assert_nothing_left(&e);
        assert!(!e.lib.join("收集箱").exists());
    }

    #[test]
    fn stale_target_rejected() {
        let e = env();
        let mut c = Conn::new(&e.cfg);
        assert_eq!(c.hello()["libs"][0]["uid"], "u1");
        save(
            &e.cfg,
            &ListFile {
                libraries: vec![ListEntry {
                    path: "/somewhere/else".into(),
                    uid: "u2".into(),
                    count: None,
                    ..Default::default()
                }],
                default: Some("u2".into()),
                inbox: String::new(),
                inbox_card: None,
            },
        )
        .unwrap();
        let r = c.begin(json!({"lib":"u1","rel":"","size":10}));
        assert_eq!(r["code"], "badTarget", "{r}");
        fs::write(e.cfg.join("libraries.json"), "{").unwrap();
        let r = c.begin(json!({"lib":"u1","rel":"","size":10}));
        assert_eq!(r["code"], "noLibrary", "{r}");
        c.close();
        assert_nothing_left(&e);
    }

    #[test]
    fn queue_failure_removes_file() {
        let e = env();
        fs::write(e.cfg.join(QUEUE_DIR), b"not a dir").unwrap();
        let mut c = Conn::new(&e.cfg);
        let r = c.put(&jpeg(9), 1, json!({"lib":"u1","rel":"新/更深"}));
        assert_eq!(r["code"], "queueFailed", "{r}");
        c.close();
        assert!(!e.lib.join("新").exists());
        assert_eq!(names(&e.lib), Vec::<String>::new());
    }

    #[test]
    fn unknown_request() {
        let e = env();
        let mut c = Conn::new(&e.cfg);
        c.send(json!({"type":"zzz","id":"9"}));
        let r = c.recv();
        assert_eq!(r["ok"], false);
        assert_eq!(r["id"], "9");
        assert_eq!(r["code"], "unknownRequest");
        assert_eq!(c.hello()["ok"], true);
        c.close();
    }

    #[test]
    fn target_turned_read_only_before_end() {
        let e = env();
        let data = jpeg(10);
        let mut c = Conn::new(&e.cfg);
        assert_eq!(c.begin(json!({"size": data.len()}))["ok"], true);
        c.chunk(0, &data);
        fs::create_dir_all(e.lib.join(".glance")).unwrap();
        fs::write(
            e.lib.join(".glance/annotations.json"),
            r#"{"format":99,"uid":"u1","items":{}}"#,
        )
        .unwrap();
        assert_eq!(c.end()["code"], "libraryReadOnly");
        c.close();
        assert_nothing_left(&e);
        assert!(!e.lib.join("收集箱").exists());
    }

    #[test]
    fn library_removed_before_end() {
        let e = env();
        let data = jpeg(11);
        let mut c = Conn::new(&e.cfg);
        assert_eq!(
            c.begin(json!({"lib":"u1","rel":"a","size": data.len()}))["ok"],
            true
        );
        c.chunk(0, &data);
        save(&e.cfg, &ListFile::default()).unwrap();
        assert_eq!(c.end()["code"], "noLibrary");
        c.close();
        assert_nothing_left(&e);
        assert!(!e.lib.join("a").exists());
    }

    #[test]
    fn library_moved_before_end_is_bad_target() {
        let e = env();
        let data = jpeg(12);
        let other = e.lib.with_file_name("另一个");
        fs::create_dir_all(&other).unwrap();
        let mut c = Conn::new(&e.cfg);
        assert_eq!(c.begin(json!({"size": data.len()}))["ok"], true);
        c.chunk(0, &data);
        // 同一个 uid 换了路径：解析出的目录与 begin 时不同
        save(
            &e.cfg,
            &ListFile {
                libraries: vec![ListEntry {
                    path: other.to_string_lossy().into_owned(),
                    uid: "u1".into(),
                    count: None,
                    ..Default::default()
                }],
                default: Some("u1".into()),
                inbox: String::new(),
                inbox_card: None,
            },
        )
        .unwrap();
        assert_eq!(c.end()["code"], "badTarget");
        c.close();
        assert_nothing_left(&e);
        assert!(names(&other).is_empty());
    }

    #[test]
    fn malformed_chunk_fails_transfer_silently() {
        let e = env();
        let data = jpeg(13);
        let mut c = Conn::new(&e.cfg);
        assert_eq!(c.begin(json!({"size": data.len()}))["ok"], true);
        // 缺 data 字段：解析失败，但类型是 chunk，不应答
        c.send(json!({"type":"chunk","id":"c","seq":0}));
        c.chunk(0, &data);
        let r = c.end();
        assert_eq!(r["id"], "e", "{r}");
        assert_eq!(r["code"], "badRequest");
        c.close();
        assert_nothing_left(&e);
    }

    #[test]
    fn malformed_chunk_without_transfer_is_silent() {
        let e = env();
        let mut c = Conn::new(&e.cfg);
        c.send(json!({"type":"chunk","id":"c"}));
        let r = c.hello();
        assert_eq!(r["id"], "h", "{r}");
        c.close();
    }

    #[test]
    fn failed_cleanup_logs_file_name_only() {
        let t = tempfile::tempdir().unwrap();
        let out = WriteOutcome {
            path: t.path().join("秘密目录").join("a.jpg"),
            new_dirs: vec![],
        };
        let mut log = Vec::new();
        discard_written(&out, &mut log);
        let line = String::from_utf8(log).unwrap();
        assert_eq!(line.lines().count(), 1, "{line}");
        assert!(line.contains("a.jpg"), "{line}");
        assert!(!line.contains("秘密目录"), "{line}");

        let mut log = Vec::new();
        let f = t.path().join("b.jpg");
        fs::write(&f, b"x").unwrap();
        discard_written(
            &WriteOutcome {
                path: f.clone(),
                new_dirs: vec![],
            },
            &mut log,
        );
        assert!(log.is_empty());
        assert!(!f.exists());
    }

    #[test]
    fn screenshot_name_used() {
        let e = env();
        let mut c = Conn::new(&e.cfg);
        let shot = json!({"shot":"20261202_143200","imageUrl":""});
        let r = c.put(&png(1), 1, shot.clone());
        assert_eq!(r["name"], "screenshot_20261202_143200.png", "{r}");
        let r = c.put(&png(2), 1, shot);
        assert_eq!(r["name"], "screenshot_20261202_143200_2.png", "{r}");
        let r = c.begin(json!({"shot":"2026","size":10}));
        assert_eq!(r["code"], "badRequest");
        c.close();
    }
}
