//! `<素材库>/.glance/annotations.json` 的读写、备份轮转与逐项合并。

use super::model::{Items, RETENTION_MS};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub const FORMAT: u32 = 1;
pub const FILE: &str = "annotations.json";
const TMP: &str = "annotations.json.tmp";
const BACKUPS: u8 = 3;
/// 超过这个大小的标注文件（主文件、备份、冲突副本）一律不读。
const MAX_FILE: u64 = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Doc {
    pub format: u32,
    pub uid: String,
    pub items: Items,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStamp {
    pub len: u64,
    pub mtime_ms: i64,
}

#[derive(Debug, PartialEq)]
pub enum Loaded {
    /// 没有 .glance 或没有主文件（不会去翻备份）。
    Fresh,
    Ok(Doc, FileStamp),
    /// 用了第 `from` 份备份；坏主文件已改名为 `annotations.broken-<毫秒>.json`。
    Restored {
        doc: Doc,
        stamp: FileStamp,
        from: u8,
    },
    /// format 比 `FORMAT` 大：只读。
    ReadOnly(Doc, FileStamp),
    /// 主文件与备份都读不出。
    Unreadable,
}

#[derive(Debug, PartialEq)]
pub enum ParseError {
    Bad,
    Newer(Doc),
}

#[derive(Serialize)]
struct DocOut<'a> {
    format: u32,
    uid: &'a str,
    items: &'a Items,
}

#[derive(Deserialize)]
struct DocIn {
    format: u32,
    uid: String,
    items: Items,
}

pub fn to_json(doc: &Doc) -> String {
    let out = DocOut {
        format: doc.format,
        uid: &doc.uid,
        items: &doc.items,
    };
    serde_json::to_string_pretty(&out).unwrap_or_default()
}

/// 键是相对素材库根目录、用 `/` 连接的普通名字：没有空段、`.`、`..`、反斜杠、绝对路径或盘符。
/// 不合格的键会让按键拼出的路径跑到素材库以外，读的时候直接丢掉。标注文件会随网盘在两种系统间
/// 同步，所以盘符（`C:` 开头的段）在 macOS 上也不收。
pub fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && !key.contains('\\')
        && key.split('/').all(|seg| {
            let b = seg.as_bytes();
            if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
                return false;
            }
            let mut c = Path::new(seg).components();
            matches!(c.next(), Some(std::path::Component::Normal(n)) if n == seg)
                && c.next().is_none()
        })
}

fn keep_valid_keys(mut items: Items) -> Items {
    items.retain(|k, _| valid_key(k));
    items
}

pub fn parse(bytes: &[u8]) -> Result<Doc, ParseError> {
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| ParseError::Bad)?;
    let format = value
        .get("format")
        .and_then(|f| f.as_u64())
        .and_then(|f| u32::try_from(f).ok())
        .ok_or(ParseError::Bad)?;
    let parsed = serde_json::from_value::<DocIn>(value.clone());
    if format > FORMAT {
        // 比自己新的格式：尽力读出，读不出就给空内容，调用方按只读处理。
        let doc = match parsed {
            Ok(d) => Doc {
                format: d.format,
                uid: d.uid,
                items: keep_valid_keys(d.items),
            },
            Err(_) => Doc {
                format,
                uid: value
                    .get("uid")
                    .and_then(|u| u.as_str())
                    .unwrap_or_default()
                    .to_string(),
                items: Items::new(),
            },
        };
        return Err(ParseError::Newer(doc));
    }
    let d = parsed.map_err(|_| ParseError::Bad)?;
    Ok(Doc {
        format: d.format,
        uid: d.uid,
        items: keep_valid_keys(d.items),
    })
}

fn backup_path(dir: &Path, n: u8) -> PathBuf {
    dir.join(format!("annotations.{n}.json"))
}

fn stamp_of(meta: &fs::Metadata) -> FileStamp {
    let mtime_ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as i64);
    FileStamp {
        len: meta.len(),
        mtime_ms,
    }
}

pub fn stamp(dir: &Path) -> Option<FileStamp> {
    fs::metadata(dir.join(FILE)).ok().map(|m| stamp_of(&m))
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

enum Read {
    Missing,
    Io,
    Bad,
    Doc(Doc, FileStamp, bool),
}

fn read_one(path: &Path) -> Read {
    match fs::metadata(path) {
        Ok(m) if m.len() > MAX_FILE => return Read::Io,
        _ => {}
    }
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Read::Missing,
        Err(_) => return Read::Io,
    };
    let st = fs::metadata(path)
        .map(|m| stamp_of(&m))
        .unwrap_or(FileStamp {
            len: bytes.len() as u64,
            mtime_ms: 0,
        });
    match parse(&bytes) {
        Ok(d) => Read::Doc(d, st, false),
        Err(ParseError::Newer(d)) => Read::Doc(d, st, true),
        Err(ParseError::Bad) => Read::Bad,
    }
}

pub fn load(dir: &Path) -> Loaded {
    let main = dir.join(FILE);
    let mut main_missing = false;
    match read_one(&main) {
        Read::Missing => main_missing = true,
        Read::Doc(d, st, false) => return Loaded::Ok(d, st),
        Read::Doc(d, st, true) => return Loaded::ReadOnly(d, st),
        Read::Bad => {
            // 读到半截或损坏的主文件：留着，改名，不重写。
            let broken = dir.join(format!("annotations.broken-{}.json", now_ms()));
            let _ = fs::rename(&main, broken);
        }
        Read::Io => {}
    }
    let mut any_backup = false;
    for n in 1..=BACKUPS {
        match read_one(&backup_path(dir, n)) {
            Read::Doc(doc, stamp, false) => {
                return Loaded::Restored {
                    doc,
                    stamp,
                    from: n,
                };
            }
            Read::Doc(d, st, true) => return Loaded::ReadOnly(d, st),
            Read::Missing => {}
            _ => any_backup = true,
        }
    }
    // 主文件缺失且备份也都不在：全新；否则（含崩溃后只剩备份）读不出就是读不出。
    if main_missing && !any_backup {
        Loaded::Fresh
    } else {
        Loaded::Unreadable
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Probe {
    Writable,
    ReadOnly,
}

/// 同 `load` 的判断，但不改名、不写：收件进程用它决定能不能收。
/// 全新、读得出的主文件或备份算可写；更新的 `format` 或主文件与备份都读不出算只读。
pub fn probe(dir: &Path) -> Probe {
    let mut main_missing = false;
    match read_one(&dir.join(FILE)) {
        Read::Missing => main_missing = true,
        Read::Doc(_, _, false) => return Probe::Writable,
        Read::Doc(_, _, true) => return Probe::ReadOnly,
        Read::Bad | Read::Io => {}
    }
    let mut any_backup = false;
    for n in 1..=BACKUPS {
        match read_one(&backup_path(dir, n)) {
            Read::Doc(_, _, false) => return Probe::Writable,
            Read::Doc(_, _, true) => return Probe::ReadOnly,
            Read::Missing => {}
            _ => any_backup = true,
        }
    }
    if main_missing && !any_backup {
        Probe::Writable
    } else {
        Probe::ReadOnly
    }
}

fn rename_if_exists(from: &Path, to: &Path) -> io::Result<()> {
    match fs::rename(from, to) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}

#[cfg(windows)]
fn hide(dir: &Path) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, SetFileAttributesW};
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_HIDDEN);
    }
}

pub fn save(dir: &Path, doc: &Doc) -> io::Result<FileStamp> {
    #[cfg(windows)]
    let existed = dir.is_dir();
    fs::create_dir_all(dir)?;
    #[cfg(windows)]
    if !existed {
        hide(dir);
    }
    let tmp = dir.join(TMP);
    let write = || -> io::Result<()> {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(to_json(doc).as_bytes())?;
        f.sync_all()
    };
    if let Err(e) = write() {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    let main = dir.join(FILE);
    let rotate = || -> io::Result<()> {
        match fs::remove_file(backup_path(dir, BACKUPS)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        for n in (1..BACKUPS).rev() {
            rename_if_exists(&backup_path(dir, n), &backup_path(dir, n + 1))?;
        }
        rename_if_exists(&main, &backup_path(dir, 1))
    };
    if let Err(e) = rotate() {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = fs::rename(&tmp, &main) {
        // 主文件已轮转走，尽量放回，免得留下没有主文件的状态。
        if !main.exists() {
            let _ = fs::rename(backup_path(dir, 1), &main);
        }
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(fs::metadata(&main)
        .map(|m| stamp_of(&m))
        .unwrap_or(FileStamp {
            len: 0,
            mtime_ms: 0,
        }))
}

/// 逐项取 `t` 大的；相等取 `theirs`。
pub fn merge(ours: &Items, theirs: &Items) -> Items {
    let mut out = ours.clone();
    for (k, r) in theirs {
        match out.get(k) {
            Some(o) if o.t > r.t => {}
            _ => {
                out.insert(k.clone(), r.clone());
            }
        }
    }
    out
}

pub fn purge(items: &mut Items, now_ms: i64) -> bool {
    let before = items.len();
    items.retain(|_, r| match r.gone {
        Some(g) => now_ms - g <= RETENTION_MS,
        None if r.is_clear() => now_ms - r.t <= RETENTION_MS,
        None => true,
    });
    items.len() != before
}

fn is_numbered_backup(name: &str) -> bool {
    name.strip_prefix("annotations.")
        .and_then(|r| r.strip_suffix(".json"))
        .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
}

pub fn conflict_copies(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = rd
        .flatten()
        .filter(|e| {
            let n = e.file_name();
            let Some(n) = n.to_str() else { return false };
            n.starts_with("annotations")
                && n.ends_with(".json")
                && n != FILE
                && !is_numbered_backup(n)
                && !n.starts_with("annotations.broken-")
                && e.metadata()
                    .is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE)
        })
        .map(|e| e.path())
        .collect();
    out.sort();
    out
}

pub fn retire_conflict(path: &Path) -> io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "bad name"))?;
    let stem = name.strip_suffix(".json").unwrap_or(name);
    let mut target = dir.join(format!("merged-{name}"));
    let mut n = 2;
    while target.exists() {
        target = dir.join(format!("merged-{stem}-{n}.json"));
        n += 1;
    }
    fs::rename(path, target)
}

pub fn new_uid(seed: &Path) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let mut h = blake3::Hasher::new();
    h.update(seed.to_string_lossy().as_bytes());
    h.update(&nanos.to_le_bytes());
    h.update(&std::process::id().to_le_bytes());
    h.finalize().as_bytes()[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::model::Record;
    use super::*;

    const DAY: i64 = 86_400_000;

    #[test]
    fn parse_drops_keys_that_are_not_plain_relative_names() {
        let json = r#"{"format":1,"uid":"u","items":{
            "a.png":{"t":1},"sub/b.png":{"t":1},
            "../x.png":{"t":1},"sub/../../y.png":{"t":1},"./z.png":{"t":1},
            "/etc/p.png":{"t":1},"a//b.png":{"t":1},"":{"t":1},"d/":{"t":1},
            "C:/w.png":{"t":1},"a\\b.png":{"t":1}}}"#;
        let doc = parse(json.as_bytes()).unwrap();
        let keys: Vec<&str> = doc.items.keys().map(|k| k.as_str()).collect();
        assert_eq!(keys, vec!["a.png", "sub/b.png"]);
        let newer = json.replace(r#""format":1"#, r#""format":9"#);
        match parse(newer.as_bytes()) {
            Err(ParseError::Newer(d)) => assert_eq!(d.items.len(), 2),
            _ => panic!(),
        }
    }

    fn tagged(t: i64, tags: &[&str]) -> Record {
        Record {
            t,
            tags: tags.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }
    fn doc(uid: &str, items: Items) -> Doc {
        Doc {
            format: FORMAT,
            uid: uid.into(),
            items,
        }
    }

    #[test]
    fn roundtrip_is_stable_and_sorted() {
        let mut items = Items::new();
        items.insert("b.png".into(), tagged(2, &["x"]));
        items.insert("a.png".into(), tagged(1, &["y"]));
        let d = doc("u1", items);
        let s = to_json(&d);
        assert!(s.find("a.png").unwrap() < s.find("b.png").unwrap());
        assert!(s.find("\"format\"").unwrap() < s.find("\"uid\"").unwrap());
        assert!(s.find("\"uid\"").unwrap() < s.find("\"items\"").unwrap());
        assert!(s.contains("\n  \"uid\""));
        assert_eq!(parse(s.as_bytes()).unwrap(), d);
        assert_eq!(to_json(&d), s);
    }

    #[test]
    fn roundtrip_keeps_unusual_names() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(".glance");
        let key = "武将 立绘/蜀国#1/赵云 100%.png";
        let mut items = Items::new();
        items.insert(key.into(), tagged(1, &["a"]));
        let d = doc("u", items);
        save(&dir, &d).unwrap();
        match load(&dir) {
            Loaded::Ok(got, _) => assert_eq!(got, d),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn save_rotates_three_backups() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(".glance");
        for i in 1..=5 {
            save(&dir, &doc(&format!("u{i}"), Items::new())).unwrap();
        }
        for f in [
            FILE,
            "annotations.1.json",
            "annotations.2.json",
            "annotations.3.json",
        ] {
            assert!(dir.join(f).exists(), "{f}");
        }
        assert!(!dir.join("annotations.4.json").exists());
        assert!(
            fs::read_to_string(dir.join("annotations.1.json"))
                .unwrap()
                .contains("u4")
        );
        assert!(fs::read_to_string(dir.join(FILE)).unwrap().contains("u5"));
        assert!(!dir.join(TMP).exists());
    }

    #[test]
    fn truncated_main_uses_backup_and_keeps_broken() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(".glance");
        let first = doc("u1", Items::new());
        save(&dir, &first).unwrap();
        save(&dir, &doc("u2", Items::new())).unwrap();
        let main = dir.join(FILE);
        let full = fs::read(&main).unwrap();
        fs::write(&main, &full[..10]).unwrap();
        match load(&dir) {
            Loaded::Restored { doc, from, .. } => {
                assert_eq!(from, 1);
                assert_eq!(doc, first);
            }
            other => panic!("{other:?}"),
        }
        let broken: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("annotations.broken-")
            })
            .collect();
        assert_eq!(broken.len(), 1);
        assert_eq!(fs::read(broken[0].path()).unwrap(), &full[..10]);
        assert!(!main.exists());
    }

    #[test]
    fn missing_main_with_backup_is_restored() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(".glance");
        let first = doc("u1", Items::new());
        save(&dir, &first).unwrap();
        save(&dir, &doc("u2", Items::new())).unwrap();
        fs::remove_file(dir.join(FILE)).unwrap();
        match load(&dir) {
            Loaded::Restored { doc, from, .. } => {
                assert_eq!(from, 1);
                assert_eq!(doc, first);
            }
            other => panic!("{other:?}"),
        }
        fs::write(dir.join("annotations.1.json"), "garbage").unwrap();
        assert_eq!(load(&dir), Loaded::Unreadable);
    }

    #[test]
    fn oversized_files_are_skipped() {
        let tmp = tempfile::tempdir().unwrap();
        let big = tmp.path().join("annotations (1).json");
        let f = fs::File::create(&big).unwrap();
        f.set_len(MAX_FILE + 1).unwrap();
        assert!(conflict_copies(tmp.path()).is_empty());
        let main = tmp.path().join(FILE);
        let f = fs::File::create(&main).unwrap();
        f.set_len(MAX_FILE + 1).unwrap();
        assert_eq!(load(tmp.path()), Loaded::Unreadable);
        assert!(main.exists());
    }

    #[test]
    fn newer_format_is_read_only() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(
            tmp.path().join(FILE),
            r#"{"format":2,"uid":"x","items":{},"extra":1}"#,
        )
        .unwrap();
        assert!(matches!(load(tmp.path()), Loaded::ReadOnly(d, _) if d.uid == "x"));
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let s = r#"{"format":1,"uid":"x","zzz":[1],"items":{"a":{"t":1,"new":true}}}"#;
        assert_eq!(parse(s.as_bytes()).unwrap().items["a"].t, 1);
        assert_eq!(parse(b"nope"), Err(ParseError::Bad));
        assert_eq!(parse(br#"{"uid":"x","items":{}}"#), Err(ParseError::Bad));
    }

    #[test]
    fn missing_dir_is_fresh() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(load(&tmp.path().join(".glance")), Loaded::Fresh);
        assert_eq!(load(tmp.path()), Loaded::Fresh);
    }

    #[test]
    fn all_unreadable() {
        let tmp = tempfile::tempdir().unwrap();
        for f in [
            FILE,
            "annotations.1.json",
            "annotations.2.json",
            "annotations.3.json",
        ] {
            fs::write(tmp.path().join(f), "garbage").unwrap();
        }
        assert_eq!(load(tmp.path()), Loaded::Unreadable);
    }

    #[test]
    fn merge_takes_newer_t_per_key() {
        let mut ours = Items::new();
        ours.insert("a".into(), tagged(5, &["x"]));
        ours.insert("b".into(), tagged(9, &[]));
        let mut theirs = Items::new();
        theirs.insert("a".into(), tagged(7, &["y"]));
        theirs.insert("c".into(), tagged(1, &[]));
        let m = merge(&ours, &theirs);
        assert_eq!(m["a"].tags, vec!["y"]);
        assert_eq!(m["b"].t, 9);
        assert_eq!(m["c"].t, 1);
    }

    #[test]
    fn merge_clear_record_beats_older_live() {
        let mut ours = Items::new();
        ours.insert("a".into(), tagged(8, &[]));
        let mut theirs = Items::new();
        theirs.insert("a".into(), tagged(6, &["x"]));
        assert!(merge(&ours, &theirs)["a"].is_clear());
    }

    #[test]
    fn merge_tie_prefers_theirs() {
        let mut ours = Items::new();
        ours.insert("a".into(), tagged(5, &["x"]));
        let mut theirs = Items::new();
        theirs.insert("a".into(), tagged(5, &["y"]));
        assert_eq!(merge(&ours, &theirs)["a"].tags, vec!["y"]);
    }

    #[test]
    fn purge_drops_old_gone_and_clear_only() {
        let now = 40 * DAY;
        let mut items = Items::new();
        let gone = |t: i64| Record {
            gone: Some(t),
            ..tagged(t, &["x"])
        };
        items.insert("gone_new".into(), gone(now - DAY));
        items.insert("gone_old".into(), gone(now - 31 * DAY));
        items.insert("clear_old".into(), tagged(now - 31 * DAY, &[]));
        items.insert("clear_new".into(), tagged(now - DAY, &[]));
        items.insert("live_old".into(), tagged(now - 100 * DAY, &["x"]));
        assert!(purge(&mut items, now));
        let keys: Vec<_> = items.keys().cloned().collect();
        assert_eq!(keys, vec!["clear_new", "gone_new", "live_old"]);
        assert!(!purge(&mut items, now));
    }

    #[test]
    fn conflict_copies_match_rule() {
        let tmp = tempfile::tempdir().unwrap();
        for f in [
            "annotations.json",
            "annotations.1.json",
            "annotations.json.tmp",
            "annotations.broken-1.json",
            "annotations (1).json",
            "annotations (冲突的副本 2026-12-01).json",
            "merged-annotations (2).json",
            "other.json",
        ] {
            fs::write(tmp.path().join(f), "{}").unwrap();
        }
        let got: Vec<String> = conflict_copies(tmp.path())
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            got,
            vec![
                "annotations (1).json".to_string(),
                "annotations (冲突的副本 2026-12-01).json".to_string()
            ]
        );
    }

    #[test]
    fn retire_conflict_renames_without_clobbering() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("annotations (1).json");
        fs::write(&p, "one").unwrap();
        retire_conflict(&p).unwrap();
        assert!(!p.exists());
        assert_eq!(
            fs::read_to_string(tmp.path().join("merged-annotations (1).json")).unwrap(),
            "one"
        );
        fs::write(&p, "two").unwrap();
        retire_conflict(&p).unwrap();
        assert_eq!(
            fs::read_to_string(tmp.path().join("merged-annotations (1)-2.json")).unwrap(),
            "two"
        );
        assert_eq!(
            fs::read_to_string(tmp.path().join("merged-annotations (1).json")).unwrap(),
            "one"
        );
    }

    #[test]
    fn new_uid_is_16_hex_and_varies() {
        let a = new_uid(Path::new("/x"));
        assert_eq!(a.len(), 16);
        assert!(a.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_ne!(a, new_uid(Path::new("/x")));
    }

    /// 5 万条、每条 3 个标签与指纹：`save` 与 `load` 各跑 5 次取中位数。目标写出 ≤ 200 ms。
    /// `cargo test --release -p glance timing_50k -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn timing_50k() {
        use super::super::model::Fingerprint;
        use std::time::Instant;
        let mut items = Items::new();
        for i in 0..50_000u32 {
            let mut b3 = [0u8; 16];
            b3[..4].copy_from_slice(&i.to_le_bytes());
            let rec = Record {
                t: 1_764_000_000_000 + i as i64,
                tags: vec![
                    format!("角色/武将{}", i % 97),
                    format!("风格{}", i % 13),
                    "参考".to_string(),
                ],
                fp: Some(Fingerprint {
                    size: 100_000 + i as u64,
                    mtime_ms: 1_763_000_000_000 + i as i64,
                    b3,
                }),
                ..Default::default()
            };
            items.insert(format!("立绘/第{}组/图片_{:05}.png", i / 500, i), rec);
        }
        let d = doc("0123456789abcdef", items);
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(".glance");
        let median = |mut v: Vec<f64>| {
            v.sort_by(|a, b| a.partial_cmp(b).unwrap());
            v[v.len() / 2]
        };
        let mut saves = Vec::new();
        for _ in 0..5 {
            let t0 = Instant::now();
            save(&dir, &d).unwrap();
            saves.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        let mut loads = Vec::new();
        for _ in 0..5 {
            let t0 = Instant::now();
            match load(&dir) {
                Loaded::Ok(got, _) => assert_eq!(got.items.len(), 50_000),
                other => panic!("{:?}", std::mem::discriminant(&other)),
            }
            loads.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        let size = fs::metadata(dir.join(FILE)).unwrap().len();
        println!(
            "timing_50k: 文件 {:.1} MB；save 中位数 {:.1} ms {:?}；load 中位数 {:.1} ms {:?}",
            size as f64 / 1_048_576.0,
            median(saves.clone()),
            saves,
            median(loads.clone()),
            loads
        );
    }

    #[test]
    fn probe_matches_load_without_side_effects() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(".glance");
        assert_eq!(probe(&dir), Probe::Writable);
        fs::create_dir(&dir).unwrap();
        assert_eq!(probe(&dir), Probe::Writable);
        fs::write(dir.join(FILE), "{broken").unwrap();
        assert_eq!(probe(&dir), Probe::ReadOnly);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::write(backup_path(&dir, 2), to_json(&doc("u", Items::new()))).unwrap();
        assert_eq!(probe(&dir), Probe::Writable);
        assert_eq!(fs::read(dir.join(FILE)).unwrap(), b"{broken");
        fs::write(dir.join(FILE), r#"{"format":99,"uid":"u","items":{}}"#).unwrap();
        assert_eq!(probe(&dir), Probe::ReadOnly);
    }

    #[test]
    fn stamp_matches_save() {
        let tmp = tempfile::tempdir().unwrap();
        let st = save(tmp.path(), &doc("u", Items::new())).unwrap();
        assert_eq!(stamp(tmp.path()), Some(st));
        assert_eq!(stamp(&tmp.path().join("nope")), None);
    }
}
