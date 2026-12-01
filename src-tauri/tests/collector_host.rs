//! 以真实可执行文件走一遍收件模式：浏览器会这样启动 Glance。
#![cfg(debug_assertions)] // 开发 ID 只在调试构建里放行

use glance_lib::collect::ids::DEV_ID;
use glance_lib::collect::queue::{RecordKind, read_all};
use glance_lib::library::list::{ListEntry, ListFile, save};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn spawn(cfg: &Path, id: &str) -> Child {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_glance"));
    cmd.arg(format!("chrome-extension://{id}/"));
    if cfg!(windows) {
        cmd.arg("--parent-window=0");
    }
    cmd.env("GLANCE_CONFIG_DIR", cfg)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

fn send(w: &mut impl Write, v: Value) {
    let b = serde_json::to_vec(&v).unwrap();
    w.write_all(&(b.len() as u32).to_ne_bytes()).unwrap();
    w.write_all(&b).unwrap();
    w.flush().unwrap();
}

fn recv(r: &mut impl Read) -> Value {
    let mut n = [0u8; 4];
    r.read_exact(&mut n).unwrap();
    let mut b = vec![0u8; u32::from_ne_bytes(n) as usize];
    r.read_exact(&mut b).unwrap();
    serde_json::from_slice(&b).unwrap()
}

fn wait(child: &mut Child, limit: Duration) -> Option<i32> {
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
            }],
            default: Some("u1".into()),
            inbox: String::new(),
        },
    )
    .unwrap();

    let mut child = spawn(&cfg, DEV_ID);
    let mut w = child.stdin.take().unwrap();
    let mut r = child.stdout.take().unwrap();

    send(
        &mut w,
        json!({"type":"hello","id":"1","v":1,"ext":"0.1.0","browser":"chrome","lang":"zh-CN"}),
    );
    let h = recv(&mut r);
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
    assert_eq!(recv(&mut r)["ok"], true);
    for (i, c) in data.chunks(2000).enumerate() {
        send(
            &mut w,
            json!({"type":"chunk","id":"3","seq":i,"data":b64(c)}),
        );
    }
    send(&mut w, json!({"type":"end","id":"4"}));
    let e = recv(&mut r);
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
