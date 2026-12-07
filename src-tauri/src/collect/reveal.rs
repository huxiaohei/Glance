//! “在 Glance 中查看”的令牌表：收件进程签发、运行中的 Glance 解析。
//!
//! 令牌存在配置目录的 `collect-reveal.json`，不存内存：Chrome 与 Edge 各起各的收件进程，
//! 服务工作线程被回收后重连出的是另一个进程，只有存文件才能让提示期内点按钮必然有效。
//! 两个进程同时签发时最多丢掉对方刚写的一条（点按钮时按“查不到”处理），但写盘走
//! `state::store::save`（临时文件加原子改名），不会写出坏文件。扩展只拿到令牌，拿不到路径。

use serde::{Deserialize, Serialize};
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::state::store;

pub const REVEAL_FILE: &str = "collect-reveal.json";
pub const MAX_TOKENS: usize = 32;
pub const TOKEN_TTL_MS: i64 = 10 * 60 * 1000;

static SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Serialize, Deserialize, Clone)]
struct Item {
    token: String,
    path: PathBuf,
    ms: i64,
}

#[derive(Serialize, Deserialize)]
struct File {
    format: u32,
    items: Vec<Item>,
}

fn load(config_dir: &Path) -> Vec<Item> {
    std::fs::read(config_dir.join(REVEAL_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice::<File>(&b).ok())
        .filter(|f| f.format == 1)
        .map(|f| f.items)
        .unwrap_or_default()
}

fn new_token(now_ms: i64) -> String {
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut out = 0u128;
    for salt in 0..2u64 {
        let mut h = RandomState::new().build_hasher();
        h.write_u128(nanos);
        h.write_u32(std::process::id());
        h.write_u64(seq);
        h.write_i64(now_ms);
        h.write_u64(salt);
        out = (out << 64) | h.finish() as u128;
    }
    format!("{out:032x}")
}

/// 新令牌（32 位小写十六进制），记下 path；先剔掉过期项，再只留最新 `MAX_TOKENS` 条。
pub fn issue(config_dir: &Path, path: &Path, now_ms: i64) -> std::io::Result<String> {
    let mut items = load(config_dir);
    items.retain(|i| now_ms - i.ms <= TOKEN_TTL_MS);
    let token = new_token(now_ms);
    items.push(Item {
        token: token.clone(),
        path: path.to_path_buf(),
        ms: now_ms,
    });
    if items.len() > MAX_TOKENS {
        let drop = items.len() - MAX_TOKENS;
        items.drain(..drop);
    }
    store::save(&config_dir.join(REVEAL_FILE), &File { format: 1, items })?;
    Ok(token)
}

/// 认得且未过期返回路径；不删除（同一张图可以多次点）。文件坏了按空表。
pub fn resolve(config_dir: &Path, token: &str, now_ms: i64) -> Option<PathBuf> {
    load(config_dir)
        .into_iter()
        .find(|i| i.token == token && now_ms - i.ms <= TOKEN_TTL_MS)
        .map(|i| i.path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    #[test]
    fn issue_then_resolve() {
        let d = tempfile::tempdir().unwrap();
        let t = issue(d.path(), &p("/a/b.png"), 1000).unwrap();
        assert_eq!(resolve(d.path(), &t, 1000), Some(p("/a/b.png")));
        assert_eq!(resolve(d.path(), "nope", 1000), None);
    }

    #[test]
    fn expired_token_is_gone() {
        let d = tempfile::tempdir().unwrap();
        let t = issue(d.path(), &p("/a"), 1000).unwrap();
        assert!(resolve(d.path(), &t, 1000 + TOKEN_TTL_MS).is_some());
        assert_eq!(resolve(d.path(), &t, 1000 + TOKEN_TTL_MS + 1), None);
    }

    #[test]
    fn keeps_newest_32() {
        let d = tempfile::tempdir().unwrap();
        let toks: Vec<String> = (0..33)
            .map(|i| issue(d.path(), &p(&format!("/a/{i}")), 1000 + i).unwrap())
            .collect();
        assert_eq!(resolve(d.path(), &toks[0], 1100), None);
        assert_eq!(resolve(d.path(), &toks[32], 1100), Some(p("/a/32")));
        assert_eq!(load(d.path()).len(), MAX_TOKENS);
    }

    #[test]
    fn issue_drops_expired_items() {
        let d = tempfile::tempdir().unwrap();
        issue(d.path(), &p("/old"), 0).unwrap();
        issue(d.path(), &p("/new"), TOKEN_TTL_MS + 5).unwrap();
        assert_eq!(load(d.path()).len(), 1);
    }

    #[test]
    fn token_issued_by_one_host_resolves_in_another() {
        let d = tempfile::tempdir().unwrap();
        let t = issue(d.path(), &p("/x/y.jpg"), 5).unwrap();
        // 没有任何进程内状态：只靠文件。
        assert_eq!(resolve(d.path(), &t, 6), Some(p("/x/y.jpg")));
        assert!(d.path().join(REVEAL_FILE).is_file());
    }

    #[test]
    fn corrupt_file_is_empty() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join(REVEAL_FILE), b"{oops").unwrap();
        assert_eq!(resolve(d.path(), "x", 0), None);
        let t = issue(d.path(), &p("/ok"), 0).unwrap();
        assert_eq!(resolve(d.path(), &t, 0), Some(p("/ok")));
    }

    #[test]
    fn wrong_format_is_empty() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join(REVEAL_FILE),
            br#"{"format":2,"items":[{"token":"t","path":"/a","ms":0}]}"#,
        )
        .unwrap();
        assert_eq!(resolve(d.path(), "t", 0), None);
    }

    #[test]
    fn tokens_are_32_hex_and_differ() {
        let d = tempfile::tempdir().unwrap();
        let a = issue(d.path(), &p("/a"), 1).unwrap();
        let b = issue(d.path(), &p("/a"), 1).unwrap();
        for t in [&a, &b] {
            assert_eq!(t.len(), 32);
            assert!(
                t.bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
            );
        }
        assert_ne!(a, b);
    }
}
