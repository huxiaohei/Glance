//! 以真实可执行文件走一遍收件模式：浏览器会这样启动 Glance。
#![cfg(debug_assertions)] // 开发 ID 只在调试构建里放行

use glance_lib::collect::ids::DEV_ID;
use glance_lib::collect::queue::{RecordKind, read_all};
use glance_lib::library::list::{ListEntry, ListFile, save};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// 回归时宁可快速失败也不卡住：每条应答最多等这么久，测试结束（含 panic）时子进程一律结束。
const REPLY_LIMIT: Duration = Duration::from_secs(20);

struct Guard(Child);

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// 在辅助线程里读应答帧，主线程按超时收。
fn replies(mut r: impl Read + Send + 'static) -> Receiver<Value> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        loop {
            let mut n = [0u8; 4];
            if r.read_exact(&mut n).is_err() {
                break;
            }
            let mut b = vec![0u8; u32::from_ne_bytes(n) as usize];
            if r.read_exact(&mut b).is_err() {
                break;
            }
            let Ok(v) = serde_json::from_slice(&b) else {
                break;
            };
            if tx.send(v).is_err() {
                break;
            }
        }
    });
    rx
}

fn recv(rx: &Receiver<Value>) -> Value {
    rx.recv_timeout(REPLY_LIMIT)
        .expect("no reply from collector within the time limit")
}

fn spawn(cfg: &Path, id: &str) -> Guard {
    spawn_with(cfg, id, None)
}

fn spawn_with(cfg: &Path, id: &str, dryrun: Option<&Path>) -> Guard {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_glance"));
    cmd.arg(format!("chrome-extension://{id}/"));
    if cfg!(windows) {
        cmd.arg("--parent-window=0");
    }
    if let Some(d) = dryrun {
        cmd.env("GLANCE_REVEAL_DRYRUN", d);
    }
    cmd.env("GLANCE_CONFIG_DIR", cfg)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map(Guard)
        .unwrap()
}

fn send(w: &mut impl Write, v: Value) {
    let b = serde_json::to_vec(&v).unwrap();
    w.write_all(&(b.len() as u32).to_ne_bytes()).unwrap();
    w.write_all(&b).unwrap();
    w.flush().unwrap();
}

fn wait(child: &mut Guard, limit: Duration) -> Option<i32> {
    let child = &mut child.0;
    let t = Instant::now();
    while t.elapsed() < limit {
        if let Some(s) = child.try_wait().unwrap() {
            return s.code();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    None
}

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

#[test]
fn collects_through_real_process() {
    let t = tempfile::tempdir().unwrap();
    let cfg = t.path().join("cfg");
    let lib = t.path().join("库名");
    std::fs::create_dir_all(&cfg).unwrap();
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(cfg.join("settings.json"), r#"{"language":"zh-CN"}"#).unwrap();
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

    let mut child = spawn(&cfg, DEV_ID);
    let mut w = child.0.stdin.take().unwrap();
    let r = replies(child.0.stdout.take().unwrap());

    send(
        &mut w,
        json!({"type":"hello","id":"1","v":1,"ext":"0.1.0","browser":"chrome","lang":"zh-CN"}),
    );
    let h = recv(&r);
    assert_eq!(h["ok"], true, "{h}");
    assert_eq!(h["libs"][0]["name"], "库名");

    let mut data = vec![0xff, 0xd8, 0xff, 0xe0];
    data.extend((0..5000u32).map(|i| i as u8));
    send(
        &mut w,
        json!({"type":"begin","id":"2","v":1,"lib":null,"rel":"","size":data.len(),
               "imageUrl":"https://cdn.x.com/a/cyber_ronin_03.jpg","pageUrl":"https://x.com/p",
               "title":"T","tags":["角色"],"group":"g"}),
    );
    assert_eq!(recv(&r)["ok"], true);
    for (i, c) in data.chunks(2000).enumerate() {
        send(
            &mut w,
            json!({"type":"chunk","id":"3","seq":i,"data":b64(c)}),
        );
    }
    send(&mut w, json!({"type":"end","id":"4"}));
    let e = recv(&r);
    assert_eq!(e["status"], "saved", "{e}");
    assert_eq!(e["place"], "库名 / 收集箱");

    drop(w);
    assert_eq!(wait(&mut child, Duration::from_secs(5)), Some(0));

    let f = lib.join("收集箱/cyber_ronin_03.jpg");
    assert_eq!(std::fs::read(&f).unwrap(), data);
    let recs = read_all(&cfg);
    assert_eq!(recs.len(), 1);
    assert_eq!(recs[0].1.kind, RecordKind::New);
    assert_eq!(recs[0].1.tags, vec!["角色".to_string()]);
    assert!(glance_lib::collect::queue::read_heartbeat(&cfg).is_some());
}

#[test]
fn other_extension_is_refused() {
    let t = tempfile::tempdir().unwrap();
    let mut child = spawn(t.path(), "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
    assert_eq!(wait(&mut child, Duration::from_secs(5)), Some(1));
    assert_eq!(std::fs::read_dir(t.path()).unwrap().count(), 0);
}

#[test]
fn tree_lists_library_dirs() {
    let t = tempfile::tempdir().unwrap();
    let cfg = t.path().join("cfg");
    let lib = t.path().join("库名");
    std::fs::create_dir_all(&cfg).unwrap();
    std::fs::create_dir_all(lib.join("a/x")).unwrap();
    std::fs::write(cfg.join("settings.json"), r#"{"language":"zh-CN"}"#).unwrap();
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

    let mut child = spawn(&cfg, DEV_ID);
    let mut w = child.0.stdin.take().unwrap();
    let r = replies(child.0.stdout.take().unwrap());
    send(
        &mut w,
        json!({"type":"hello","id":"1","v":2,"ext":"0.1.0","browser":"chrome","lang":"zh-CN"}),
    );
    assert_eq!(recv(&r)["ok"], true);
    send(&mut w, json!({"type":"tree","id":"t","v":2,"lib":"u1"}));
    let tr = recv(&r);
    assert_eq!(tr["ok"], true, "{tr}");
    assert_eq!(tr["dirs"][0]["rel"], "a");
    assert_eq!(tr["dirs"][1]["rel"], "a/x");
    assert_eq!(tr["dirs"][1]["depth"], 1);
    assert_eq!(tr["truncated"], false);
    drop(w);
    assert_eq!(wait(&mut child, Duration::from_secs(5)), Some(0));
}

/// 建一个带默认库的配置目录，返回（配置目录，库根）。
fn reveal_setup(t: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let cfg = t.join("cfg");
    let lib = t.join("库名");
    std::fs::create_dir_all(&cfg).unwrap();
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(cfg.join("settings.json"), r#"{"language":"zh-CN"}"#).unwrap();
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
    (cfg, lib)
}

/// 第一个子进程收一张 JPEG，返回（令牌，写出的路径），子进程已关闭。
fn collect_one(cfg: &Path, lib: &Path) -> (String, std::path::PathBuf) {
    let mut child = spawn(cfg, DEV_ID);
    let mut w = child.0.stdin.take().unwrap();
    let r = replies(child.0.stdout.take().unwrap());
    send(
        &mut w,
        json!({"type":"hello","id":"1","v":2,"ext":"0.1.0","browser":"chrome","lang":"zh-CN"}),
    );
    assert_eq!(recv(&r)["ok"], true);
    let mut data = vec![0xff, 0xd8, 0xff, 0xe0];
    data.extend((0..3000u32).map(|i| i as u8));
    send(
        &mut w,
        json!({"type":"begin","id":"2","v":2,"lib":null,"rel":"","size":data.len(),
               "imageUrl":"https://cdn.x.com/a/rv_01.jpg","pageUrl":"https://x.com/p",
               "title":"T","tags":[],"group":"g"}),
    );
    assert_eq!(recv(&r)["ok"], true);
    send(
        &mut w,
        json!({"type":"chunk","id":"3","seq":0,"data":b64(&data)}),
    );
    send(&mut w, json!({"type":"end","id":"4"}));
    let e = recv(&r);
    assert_eq!(e["status"], "saved", "{e}");
    let token = e["reveal"].as_str().expect("reveal").to_string();
    drop(w);
    assert_eq!(wait(&mut child, Duration::from_secs(5)), Some(0));
    (token, lib.join("收集箱").join("rv_01.jpg"))
}

fn reveal_once(cfg: &Path, dry: &Path, token: &str) -> Value {
    let mut child = spawn_with(cfg, DEV_ID, Some(dry));
    let mut w = child.0.stdin.take().unwrap();
    let r = replies(child.0.stdout.take().unwrap());
    send(
        &mut w,
        json!({"type":"hello","id":"1","v":2,"ext":"0.1.0","browser":"chrome","lang":"zh-CN"}),
    );
    assert_eq!(recv(&r)["ok"], true);
    send(
        &mut w,
        json!({"type":"reveal","id":"r","v":2,"token":token}),
    );
    let v = recv(&r);
    drop(w);
    assert_eq!(wait(&mut child, Duration::from_secs(5)), Some(0));
    v
}

#[test]
fn reveal_opens_collected_file() {
    let t = tempfile::tempdir().unwrap();
    let (cfg, lib) = reveal_setup(t.path());
    let (token, file) = collect_one(&cfg, &lib);
    let dry = t.path().join("dry.txt");
    let v = reveal_once(&cfg, &dry, &token);
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(
        std::fs::read_to_string(&dry).unwrap(),
        file.to_string_lossy()
    );
}

#[test]
fn reveal_unknown_token_is_gone() {
    let t = tempfile::tempdir().unwrap();
    let (cfg, _lib) = reveal_setup(t.path());
    let dry = t.path().join("dry.txt");
    let v = reveal_once(&cfg, &dry, "00000000000000000000000000000000");
    assert_eq!(v["ok"], false);
    assert_eq!(v["code"], "revealGone", "{v}");
    assert!(!dry.exists());
}

#[test]
fn reveal_file_deleted_is_gone() {
    let t = tempfile::tempdir().unwrap();
    let (cfg, lib) = reveal_setup(t.path());
    let (token, file) = collect_one(&cfg, &lib);
    std::fs::remove_file(&file).unwrap();
    let dry = t.path().join("dry.txt");
    let v = reveal_once(&cfg, &dry, &token);
    assert_eq!(v["code"], "revealGone", "{v}");
    assert!(!dry.exists());
}
