//! 待登记记录与连接心跳：收件进程写小 JSON，运行中的 Glance 稍后读取并登记来源与标签。
use crate::library::model::Source;
use crate::state::store;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

pub const QUEUE_DIR: &str = "collect-queue";
const HEARTBEAT_FILE: &str = "collector.json";
const MAX_URL: usize = 2048;
const MAX_TITLE: usize = 300;
const MAX_TAG: usize = 64;
const MAX_TAGS: usize = 50;

static SEQ: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RecordKind {
    New,
    Existing,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueRecord {
    pub v: u32,
    pub kind: RecordKind,
    pub path: PathBuf,
    pub lib: String,
    pub group: String,
    pub source: Source,
    pub tags: Vec<String>,
    pub ms: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Heartbeat {
    pub last_seen_ms: i64,
    pub ext: String,
    pub proto: u32,
    pub browser: String,
}

/// 写一条记录，文件名 `<ms>-<pid>-<进程内序号>.json`（序号补足 6 位，同一毫秒内按名字排序即按
/// 写入先后）；先写临时文件再改名。
pub fn write_record(config_dir: &Path, rec: &QueueRecord) -> io::Result<PathBuf> {
    let name = format!(
        "{}-{}-{:06}.json",
        rec.ms,
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    );
    let path = config_dir.join(QUEUE_DIR).join(name);
    store::save(&path, rec)?;
    Ok(path)
}

/// 按文件名排序读出全部记录；读到字节但解析失败的改名为 `<名>.bad`（已有则改为 `<名>.bad-<毫秒>`），
/// 读不出的跳过、留待下次；目录缺失返回空。
pub fn read_all(config_dir: &Path) -> Vec<(PathBuf, QueueRecord)> {
    let dir = config_dir.join(QUEUE_DIR);
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("json"))
        .collect();
    files.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
    let mut out = Vec::new();
    for p in files {
        // 读不出（被占用、权限一时不对）留待下一次；只有读到了字节而解析失败才算坏记录。
        let Ok(bytes) = std::fs::read(&p) else {
            continue;
        };
        match serde_json::from_slice::<QueueRecord>(&bytes) {
            Ok(r) => out.push((p, r)),
            Err(_) => retire(&p),
        }
    }
    out
}

fn retire(p: &Path) {
    let mut bad = p.as_os_str().to_owned();
    bad.push(".bad");
    let mut to = PathBuf::from(&bad);
    if to.exists() {
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        bad.push(format!("-{ms}"));
        to = PathBuf::from(bad);
        if to.exists() {
            return;
        }
    }
    let _ = std::fs::rename(p, &to);
}

fn http_only(s: &str) -> String {
    let lower = s.to_ascii_lowercase();
    let ok = lower.starts_with("http://") || lower.starts_with("https://");
    if ok && s.chars().count() <= MAX_URL {
        s.to_string()
    } else {
        String::new()
    }
}

pub fn sanitize_source(page: &str, title: &str, image: &str, ms: i64) -> Source {
    Source {
        page: http_only(page),
        title: title.chars().take(MAX_TITLE).collect(),
        image: http_only(image),
        collected_ms: ms,
    }
}

pub fn sanitize_tags(tags: Vec<String>) -> Vec<String> {
    tags.into_iter()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty() && t.chars().count() <= MAX_TAG)
        .take(MAX_TAGS)
        .collect()
}

pub fn write_heartbeat(config_dir: &Path, hb: &Heartbeat) -> io::Result<()> {
    store::save(&config_dir.join(HEARTBEAT_FILE), hb)
}

pub fn read_heartbeat(config_dir: &Path) -> Option<Heartbeat> {
    let bytes = std::fs::read(config_dir.join(HEARTBEAT_FILE)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(ms: i64) -> QueueRecord {
        QueueRecord {
            v: 1,
            kind: RecordKind::New,
            path: PathBuf::from("/x/a.png"),
            lib: "uid".into(),
            group: "g".into(),
            source: sanitize_source("https://a/b", "t", "https://a/i.png", ms),
            tags: vec!["角色".into()],
            ms,
        }
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir.join(QUEUE_DIR))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn record_roundtrip_and_order() {
        let d = tempfile::tempdir().unwrap();
        let (a, b, c) = (rec(300), rec(100), rec(200));
        for r in [&a, &b, &c] {
            write_record(d.path(), r).unwrap();
        }
        let got = read_all(d.path());
        let ms: Vec<i64> = got.iter().map(|(_, r)| r.ms).collect();
        assert_eq!(ms, vec![100, 200, 300]);
        assert_eq!(got[0].1, b);
        assert_eq!(got[2].1, a);
        assert!(names(d.path()).iter().all(|n| !n.ends_with(".tmp")));
    }

    #[test]
    fn names_unique_within_process() {
        let d = tempfile::tempdir().unwrap();
        for _ in 0..100 {
            write_record(d.path(), &rec(5)).unwrap();
        }
        assert_eq!(names(d.path()).len(), 100);
        assert_eq!(read_all(d.path()).len(), 100);
    }

    #[test]
    fn bad_record_retired() {
        let d = tempfile::tempdir().unwrap();
        let q = d.path().join(QUEUE_DIR);
        std::fs::create_dir_all(&q).unwrap();
        std::fs::write(q.join("garbage.json"), b"{nope").unwrap();
        std::fs::write(q.join("x.json.tmp"), b"half").unwrap();
        assert!(read_all(d.path()).is_empty());
        assert!(!q.join("garbage.json").exists());
        assert!(q.join("garbage.json.bad").exists());
        assert!(q.join("x.json.tmp").exists());
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_record_is_kept_not_retired() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let q = d.path().join(QUEUE_DIR);
        std::fs::create_dir_all(&q).unwrap();
        let f = q.join("locked.json");
        std::fs::write(&f, b"{nope").unwrap();
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read(&f).is_ok() {
            return; // 以特权身份运行时读得出，无从构造
        }
        assert!(read_all(d.path()).is_empty());
        assert!(f.exists());
        assert!(!q.join("locked.json.bad").exists());
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
    }

    #[test]
    fn bad_record_does_not_overwrite_existing_bad() {
        let d = tempfile::tempdir().unwrap();
        let q = d.path().join(QUEUE_DIR);
        std::fs::create_dir_all(&q).unwrap();
        std::fs::write(q.join("g.json"), b"new").unwrap();
        std::fs::write(q.join("g.json.bad"), b"old").unwrap();
        assert!(read_all(d.path()).is_empty());
        assert_eq!(std::fs::read(q.join("g.json.bad")).unwrap(), b"old");
        assert!(!q.join("g.json").exists());
        let retired: Vec<_> = std::fs::read_dir(&q)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("g.json.bad-"))
            .collect();
        assert_eq!(retired.len(), 1);
        assert_eq!(std::fs::read(retired[0].path()).unwrap(), b"new");
    }

    #[test]
    fn record_name_seq_is_zero_padded() {
        let d = tempfile::tempdir().unwrap();
        let p = write_record(d.path(), &rec(7)).unwrap();
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        let seq = name.trim_end_matches(".json").rsplit('-').next().unwrap();
        assert_eq!(seq.len(), 6, "{name}");
    }

    #[test]
    fn read_all_missing_dir_is_empty() {
        let d = tempfile::tempdir().unwrap();
        assert!(read_all(&d.path().join("nope")).is_empty());
    }

    #[test]
    fn sanitize_source_rules() {
        assert_eq!(sanitize_source("javascript:x", "", "", 1).page, "");
        let long = format!("https://a/{}", "x".repeat(2039));
        assert_eq!(long.chars().count(), 2049);
        assert_eq!(sanitize_source(&long, "", "", 1).page, "");
        assert_eq!(
            sanitize_source("", "", "data:image/png;base64,", 1).image,
            ""
        );
        let s = sanitize_source("https://a/b", &"题".repeat(301), "https://a/i", 7);
        assert_eq!(s.page, "https://a/b");
        assert_eq!(s.title.chars().count(), 300);
        assert_eq!(s.collected_ms, 7);
    }

    #[test]
    fn sanitize_tags_rules() {
        let many: Vec<String> = (0..60).map(|i| format!("t{i}")).collect();
        assert_eq!(sanitize_tags(many).len(), 50);
        assert_eq!(sanitize_tags(vec!["  角色 ".into()]), vec!["角色"]);
        let long = "a".repeat(65);
        assert!(sanitize_tags(vec![long, "".into(), "  ".into()]).is_empty());
    }

    #[test]
    fn heartbeat_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        assert!(read_heartbeat(d.path()).is_none());
        let hb = Heartbeat {
            last_seen_ms: 9,
            ext: "1.0".into(),
            proto: 1,
            browser: "chrome".into(),
        };
        write_heartbeat(d.path(), &hb).unwrap();
        assert_eq!(read_heartbeat(d.path()), Some(hb));
        std::fs::write(d.path().join("collector.json"), b"zzz").unwrap();
        assert!(read_heartbeat(d.path()).is_none());
    }
}
