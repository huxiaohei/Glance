//! 索引文件读写：`.glix`（记录）与 `.glpt`（提示词）。标注不入文件。

use super::model::{Fmt, Index, Rec, RootKind, Stage};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const MAGIC: &[u8; 4] = b"GLIX";
const VERSION: u16 = 1;
const SUM_LEN: usize = 8;
/// 每张提示词至多 8 KB，超出截断。
const MAX_PROMPT: usize = 8 * 1024;
const NO_TIME: i64 = i64::MIN;
const NONE_U8: u8 = 255;
/// 一条记录的最小字节数（空路径、无颜色、无哈希）。
const MIN_REC: usize = 2 + 8 + 8 + 4 + 4 + 8 + 1 + 1 + 2 + 1 + 1 + 1 + 1 + 1;
static SEQ: AtomicU64 = AtomicU64::new(0);

pub fn index_dir(cache: &Path) -> PathBuf {
    cache.join("index")
}

/// `<前缀><BLAKE3 前 8 字节十六进制>.glix`。
fn hashed_name(prefix: &str, text: &str) -> String {
    let h = blake3::hash(text.as_bytes());
    let mut s = prefix.to_string();
    for b in &h.as_bytes()[..8] {
        s.push_str(&format!("{b:02x}"));
    }
    s.push_str(".glix");
    s
}

/// 库 uid 能直接进文件名：只含 `[A-Za-z0-9_-]`，1 到 64 个字符。
fn plain_uid(uid: &str) -> bool {
    (1..=64).contains(&uid.len())
        && uid
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// 索引文件名。库 uid 来自可手改的 `libraries.json`：不是 [`plain_uid`] 的改用它的哈希
/// （`lib~` 开头：`~` 不在 uid 允许的字符里，与直接用 uid 的 `lib-<uid>.glix` 永不重名），
/// 免得文件落到索引目录之外。
pub fn file_name(kind: &RootKind, root: &Path) -> String {
    match kind {
        RootKind::Lib { uid } if plain_uid(uid) => format!("lib-{uid}.glix"),
        RootKind::Lib { uid } => hashed_name("lib~", uid),
        RootKind::Dir => hashed_name("dir-", &root.to_string_lossy()),
    }
}

fn prompts_name(glix: &str) -> String {
    format!("{}.glpt", glix.trim_end_matches(".glix"))
}

fn fmt_code(f: Option<Fmt>) -> u8 {
    match f {
        None => NONE_U8,
        Some(Fmt::Jpeg) => 0,
        Some(Fmt::Png) => 1,
        Some(Fmt::Webp) => 2,
        Some(Fmt::Gif) => 3,
        Some(Fmt::Bmp) => 4,
        Some(Fmt::Heic) => 5,
        Some(Fmt::Heif) => 6,
        Some(Fmt::Avif) => 7,
        Some(Fmt::Svg) => 8,
        Some(Fmt::Tga) => 9,
        Some(Fmt::Tiff) => 10,
        Some(Fmt::Psd) => 11,
    }
}

fn fmt_from(c: u8) -> Option<Option<Fmt>> {
    Some(Some(match c {
        NONE_U8 => return Some(None),
        0 => Fmt::Jpeg,
        1 => Fmt::Png,
        2 => Fmt::Webp,
        3 => Fmt::Gif,
        4 => Fmt::Bmp,
        5 => Fmt::Heic,
        6 => Fmt::Heif,
        7 => Fmt::Avif,
        8 => Fmt::Svg,
        9 => Fmt::Tga,
        10 => Fmt::Tiff,
        11 => Fmt::Psd,
        _ => return None,
    }))
}

fn stage_code(s: Stage) -> u8 {
    match s {
        Stage::Listed => 0,
        Stage::Meta => 1,
        Stage::Featured => 2,
        Stage::Unreadable => 3,
    }
}

fn stage_from(c: u8) -> Option<Stage> {
    Some(match c {
        0 => Stage::Listed,
        1 => Stage::Meta,
        2 => Stage::Featured,
        3 => Stage::Unreadable,
        _ => return None,
    })
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    let b = s.as_bytes();
    let n = b.len().min(u16::MAX as usize);
    // 截在字符边界上，免得写出非法 UTF-8。
    let mut n2 = n;
    while !s.is_char_boundary(n2) {
        n2 -= 1;
    }
    out.extend_from_slice(&(n2 as u16).to_le_bytes());
    out.extend_from_slice(&b[..n2]);
}

fn header(out: &mut Vec<u8>, root: &Path) {
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    put_str(out, &root.to_string_lossy());
}

fn seal(mut out: Vec<u8>) -> Vec<u8> {
    let sum = blake3::hash(&out);
    out.extend_from_slice(&sum.as_bytes()[..SUM_LEN]);
    out
}

fn encode_glix(ix: &Index) -> Vec<u8> {
    let mut out = Vec::with_capacity(64 + ix.recs.len() * 120);
    header(&mut out, &ix.root);
    out.extend_from_slice(&(ix.recs.len() as u32).to_le_bytes());
    for r in &ix.recs {
        put_str(&mut out, &r.rel);
        out.extend_from_slice(&r.size.to_le_bytes());
        out.extend_from_slice(&r.mtime_ms.to_le_bytes());
        out.extend_from_slice(&r.w.to_le_bytes());
        out.extend_from_slice(&r.h.to_le_bytes());
        out.extend_from_slice(&r.shot_ms.unwrap_or(NO_TIME).to_le_bytes());
        out.push(fmt_code(r.fmt));
        out.push(r.flags);
        out.extend_from_slice(&r.camera.to_le_bytes());
        let n = r.colors.len().min(255);
        out.push(n as u8);
        for (rgb, share) in &r.colors[..n] {
            out.extend_from_slice(rgb);
            out.push(*share);
        }
        out.push(r.alpha_share);
        match r.hash {
            Some((a, b)) => {
                out.push(1);
                out.extend_from_slice(&a.to_le_bytes());
                out.extend_from_slice(&b.to_le_bytes());
            }
            None => out.push(0),
        }
        match r.blake {
            Some(b) => {
                out.push(1);
                out.extend_from_slice(&b);
            }
            None => out.push(0),
        }
        out.push(stage_code(r.stage));
    }
    out.extend_from_slice(&(ix.cameras.len().min(u16::MAX as usize) as u16).to_le_bytes());
    for c in ix.cameras.iter().take(u16::MAX as usize) {
        put_str(&mut out, c);
    }
    seal(out)
}

fn encode_glpt(ix: &Index) -> Vec<u8> {
    let mut out = Vec::new();
    header(&mut out, &ix.root);
    out.extend_from_slice(&(ix.prompts.len() as u32).to_le_bytes());
    let mut keys: Vec<&String> = ix.prompts.keys().collect();
    keys.sort();
    for k in keys {
        let p = &ix.prompts[k];
        let mut n = p.len().min(MAX_PROMPT);
        while !p.is_char_boundary(n) {
            n -= 1;
        }
        put_str(&mut out, k);
        out.extend_from_slice(&(n as u32).to_le_bytes());
        out.extend_from_slice(&p.as_bytes()[..n]);
    }
    seal(out)
}

fn write_atomic(path: &Path, body: &[u8]) -> io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_default();
    let tmp = dir.join(format!(
        ".{name}.{}.{}.tmp",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let run = || -> io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(body)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    };
    let r = run();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

/// 写 `.glix` 与 `.glpt`（没有提示词则删掉旧的 `.glpt`），返回写出的字节数。
pub fn save(dir: &Path, ix: &Index) -> io::Result<u64> {
    let name = file_name(&ix.kind, &ix.root);
    let glix = encode_glix(ix);
    write_atomic(&dir.join(&name), &glix)?;
    let pname = dir.join(prompts_name(&name));
    let mut total = glix.len() as u64;
    if ix.prompts.is_empty() {
        let _ = std::fs::remove_file(&pname);
    } else {
        let glpt = encode_glpt(ix);
        total += glpt.len() as u64;
        write_atomic(&pname, &glpt)?;
    }
    Ok(total)
}

struct Reader<'a> {
    b: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn left(&self) -> usize {
        self.b.len() - self.pos
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if n > self.left() {
            return None;
        }
        let s = &self.b[self.pos..self.pos + n];
        self.pos += n;
        Some(s)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|s| s[0])
    }
    fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|s| u16::from_le_bytes([s[0], s[1]]))
    }
    fn u32(&mut self) -> Option<u32> {
        self.take(4)
            .map(|s| u32::from_le_bytes(s.try_into().unwrap()))
    }
    fn u64(&mut self) -> Option<u64> {
        self.take(8)
            .map(|s| u64::from_le_bytes(s.try_into().unwrap()))
    }
    fn i64(&mut self) -> Option<i64> {
        self.u64().map(|v| v as i64)
    }
    fn str16(&mut self) -> Option<String> {
        let n = self.u16()? as usize;
        String::from_utf8(self.take(n)?.to_vec()).ok()
    }
}

/// 校验校验和、魔数、版本、根路径，返回去掉校验后的读取器（已越过头）。
fn open<'a>(bytes: &'a [u8], root: &Path) -> Option<Reader<'a>> {
    if bytes.len() < SUM_LEN {
        return None;
    }
    let (body, sum) = bytes.split_at(bytes.len() - SUM_LEN);
    if blake3::hash(body).as_bytes()[..SUM_LEN] != *sum {
        return None;
    }
    let mut r = Reader { b: body, pos: 0 };
    if r.take(4)? != MAGIC || r.u16()? != VERSION {
        return None;
    }
    r.u16()?;
    if r.str16()? != root.to_string_lossy() {
        return None;
    }
    Some(r)
}

fn decode_glix(bytes: &[u8], kind: &RootKind, root: &Path) -> Option<Index> {
    let mut r = open(bytes, root)?;
    let n = r.u32()? as usize;
    if n > r.left() / MIN_REC {
        return None;
    }
    let mut recs = Vec::with_capacity(n);
    for _ in 0..n {
        let rel = r.str16()?;
        let size = r.u64()?;
        let mtime_ms = r.i64()?;
        let w = r.u32()?;
        let h = r.u32()?;
        let shot = r.i64()?;
        let fmt = fmt_from(r.u8()?)?;
        let flags = r.u8()?;
        let camera = r.u16()?;
        let nc = r.u8()? as usize;
        let mut colors = Vec::with_capacity(nc.min(r.left() / 4));
        for _ in 0..nc {
            let c = r.take(4)?;
            colors.push(([c[0], c[1], c[2]], c[3]));
        }
        let alpha_share = r.u8()?;
        let hash = match r.u8()? {
            0 => None,
            1 => Some((r.u64()?, r.u64()?)),
            _ => return None,
        };
        let blake = match r.u8()? {
            0 => None,
            1 => Some(r.take(16)?.try_into().ok()?),
            _ => return None,
        };
        let stage = stage_from(r.u8()?)?;
        recs.push(Rec {
            rel,
            size,
            mtime_ms,
            w,
            h,
            shot_ms: (shot != NO_TIME).then_some(shot),
            fmt,
            flags,
            camera,
            colors,
            alpha_share,
            hash,
            blake,
            stage,
        });
    }
    let nc = r.u16()? as usize;
    let mut cameras = Vec::with_capacity(nc.min(r.left() / 2));
    for _ in 0..nc {
        cameras.push(r.str16()?);
    }
    if r.left() != 0 || recs.iter().any(|x| x.camera as usize > cameras.len()) {
        return None;
    }
    let mut ix = Index::new(root.to_path_buf(), kind.clone());
    ix.cameras = cameras;
    for rec in recs {
        ix.upsert(rec);
    }
    Some(ix)
}

fn decode_glpt(bytes: &[u8], root: &Path) -> Option<Vec<(String, String)>> {
    let mut r = open(bytes, root)?;
    let n = r.u32()? as usize;
    if n > r.left() / 6 {
        return None;
    }
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let k = r.str16()?;
        let len = r.u32()? as usize;
        let p = String::from_utf8(r.take(len)?.to_vec()).ok()?;
        out.push((k, p));
    }
    (r.left() == 0).then_some(out)
}

/// 读入；任何一处不对返回 `None` 并删掉坏文件。提示词文件坏了只丢提示词。
pub fn load(dir: &Path, kind: &RootKind, root: &Path) -> Option<Index> {
    let name = file_name(kind, root);
    let path = dir.join(&name);
    let bytes = std::fs::read(&path).ok()?;
    let Some(mut ix) = decode_glix(&bytes, kind, root) else {
        remove(dir, kind, root);
        return None;
    };
    let ppath = dir.join(prompts_name(&name));
    if let Ok(pb) = std::fs::read(&ppath) {
        match decode_glpt(&pb, root) {
            Some(list) => {
                for (k, p) in list {
                    ix.set_prompt(&k, Some(p));
                }
            }
            None => {
                let _ = std::fs::remove_file(&ppath);
            }
        }
    }
    ix.dirty = false;
    Some(ix)
}

pub fn remove(dir: &Path, kind: &RootKind, root: &Path) {
    let name = file_name(kind, root);
    let _ = std::fs::remove_file(dir.join(prompts_name(&name)));
    let _ = std::fs::remove_file(dir.join(name));
}

/// `dir-*.glix` 按修改时间只留最近 `keep` 个（连同 `.glpt`）。
pub fn prune_dirs(dir: &Path, keep: usize) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = rd
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.starts_with("dir-") && n.ends_with(".glix")
        })
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    for (_, p) in files.into_iter().skip(keep) {
        let _ = std::fs::remove_file(p.with_extension("glpt"));
        let _ = std::fs::remove_file(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(root: &str, kind: RootKind) -> Index {
        let mut ix = Index::new(PathBuf::from(root), kind);
        ix.cameras = vec!["Canon EOS R5".into(), "iPhone 15".into()];
        let mut a = Rec::listed("a/一.jpg", 100, 5);
        a.w = 4000;
        a.h = 3000;
        a.shot_ms = Some(1_700_000_000_123);
        a.fmt = Some(Fmt::Jpeg);
        a.flags = 5;
        a.camera = 2;
        a.colors = vec![([10, 250, 3], 60), ([1, 2, 3], 40)];
        a.alpha_share = 7;
        a.hash = Some((u64::MAX, 42));
        a.blake = Some([9; 16]);
        a.stage = Stage::Featured;
        ix.upsert(a);
        let mut b = Rec::listed("b.png", 1, -9);
        b.stage = Stage::Unreadable;
        ix.upsert(b);
        let mut c = Rec::listed("c.gif", 2, 3);
        c.fmt = Some(Fmt::Gif);
        c.stage = Stage::Meta;
        ix.upsert(c);
        ix.set_prompt("a/一.jpg", Some("a cat 猫".into()));
        ix
    }

    #[test]
    fn round_trip() {
        let d = tempfile::tempdir().unwrap();
        let ix = sample("/r", RootKind::Lib { uid: "u1".into() });
        let n = save(d.path(), &ix).unwrap();
        assert!(n > 0);
        assert!(d.path().join("lib-u1.glix").exists());
        assert!(d.path().join("lib-u1.glpt").exists());
        let back = load(d.path(), &ix.kind, &ix.root).unwrap();
        assert_eq!(back.recs, ix.recs);
        assert_eq!(back.cameras, ix.cameras);
        assert_eq!(back.prompts, ix.prompts);
        assert_eq!(back.folded, ix.folded);
        assert!(!back.dirty);
        assert!(back.recs[1].shot_ms.is_none());
        assert!(back.recs[1].colors.is_empty());
    }

    #[test]
    fn no_prompts_removes_old_glpt() {
        let d = tempfile::tempdir().unwrap();
        let mut ix = sample("/r", RootKind::Dir);
        save(d.path(), &ix).unwrap();
        ix.set_prompt("a/一.jpg", None);
        save(d.path(), &ix).unwrap();
        let p = d.path().join(prompts_name(&file_name(&ix.kind, &ix.root)));
        assert!(!p.exists());
    }

    #[test]
    fn flipped_byte_discards_file() {
        let d = tempfile::tempdir().unwrap();
        let ix = sample("/r", RootKind::Lib { uid: "u1".into() });
        save(d.path(), &ix).unwrap();
        let p = d.path().join("lib-u1.glix");
        let mut b = std::fs::read(&p).unwrap();
        let m = b.len() / 2;
        b[m] ^= 1;
        std::fs::write(&p, b).unwrap();
        assert!(load(d.path(), &ix.kind, &ix.root).is_none());
        assert!(!p.exists());
    }

    fn rewrite_sealed(p: &Path, f: impl FnOnce(&mut Vec<u8>)) {
        let mut b = std::fs::read(p).unwrap();
        b.truncate(b.len() - SUM_LEN);
        f(&mut b);
        std::fs::write(p, seal(b)).unwrap();
    }

    #[test]
    fn wrong_version_is_none() {
        let d = tempfile::tempdir().unwrap();
        let ix = sample("/r", RootKind::Lib { uid: "u1".into() });
        save(d.path(), &ix).unwrap();
        let p = d.path().join("lib-u1.glix");
        rewrite_sealed(&p, |b| b[4] = 2);
        assert!(load(d.path(), &ix.kind, &ix.root).is_none());
        assert!(!p.exists());
    }

    #[test]
    fn root_mismatch_is_none() {
        let d = tempfile::tempdir().unwrap();
        let ix = sample("/r", RootKind::Lib { uid: "u1".into() });
        save(d.path(), &ix).unwrap();
        assert!(load(d.path(), &ix.kind, Path::new("/other")).is_none());
        assert!(!d.path().join("lib-u1.glix").exists());
    }

    #[test]
    fn lying_counts_do_not_allocate_or_panic() {
        let d = tempfile::tempdir().unwrap();
        let ix = sample("/r", RootKind::Lib { uid: "u1".into() });
        save(d.path(), &ix).unwrap();
        let p = d.path().join("lib-u1.glix");
        // 记录数改成 u32::MAX。
        rewrite_sealed(&p, |b| {
            let off = 4 + 2 + 2 + 2 + 2;
            b[off..off + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        });
        assert!(load(d.path(), &ix.kind, &ix.root).is_none());
        // 截断、空文件。
        std::fs::write(&p, b"GLIX").unwrap();
        assert!(load(d.path(), &ix.kind, &ix.root).is_none());
        std::fs::write(&p, b"").unwrap();
        assert!(load(d.path(), &ix.kind, &ix.root).is_none());
    }

    #[test]
    fn bad_camera_index_is_none() {
        let d = tempfile::tempdir().unwrap();
        let mut ix = sample("/r", RootKind::Dir);
        ix.recs[0].camera = 9;
        save(d.path(), &ix).unwrap();
        assert!(load(d.path(), &ix.kind, &ix.root).is_none());
    }

    #[test]
    fn bad_prompts_file_keeps_records() {
        let d = tempfile::tempdir().unwrap();
        let ix = sample("/r", RootKind::Dir);
        save(d.path(), &ix).unwrap();
        let p = d.path().join(prompts_name(&file_name(&ix.kind, &ix.root)));
        std::fs::write(&p, b"junk").unwrap();
        let back = load(d.path(), &ix.kind, &ix.root).unwrap();
        assert_eq!(back.recs, ix.recs);
        assert!(back.prompts.is_empty());
        assert!(!p.exists());
    }

    #[test]
    fn long_prompt_truncated_at_char_boundary() {
        let d = tempfile::tempdir().unwrap();
        let mut ix = sample("/r", RootKind::Dir);
        ix.set_prompt("b.png", Some("猫".repeat(5000)));
        save(d.path(), &ix).unwrap();
        let back = load(d.path(), &ix.kind, &ix.root).unwrap();
        let p = &back.prompts["b.png"];
        assert!(p.len() <= MAX_PROMPT && !p.is_empty());
    }

    #[test]
    fn file_names() {
        let a = file_name(&RootKind::Dir, Path::new("/x/y"));
        assert!(a.starts_with("dir-") && a.ends_with(".glix") && a.len() == 4 + 16 + 5);
        assert_ne!(a, file_name(&RootKind::Dir, Path::new("/x/z")));
        assert_eq!(index_dir(Path::new("/c")), PathBuf::from("/c/index"));
    }

    #[test]
    fn library_uid_never_escapes_the_index_dir() {
        let lib = |uid: &str| file_name(&RootKind::Lib { uid: uid.into() }, Path::new("/r"));
        assert_eq!(lib("Ab_9-z"), "lib-Ab_9-z.glix");
        assert_eq!(lib(&"a".repeat(64)), format!("lib-{}.glix", "a".repeat(64)));
        for bad in ["../x", "a/b", "a\\b", "", "C:x", "点", &"a".repeat(65)] {
            let n = lib(bad);
            assert!(
                n.starts_with("lib~") && n.ends_with(".glix") && n.len() == 4 + 16 + 5,
                "{bad}: {n}"
            );
            assert!(n[4..20].bytes().all(|b| b.is_ascii_hexdigit()), "{n}");
        }
        assert_ne!(lib("../x"), lib("../y"));
        // 合规的 uid 即使长得像哈希名，也与哈希名不重合。
        let hashed = lib("../x");
        let lookalike = format!("~{}", &hashed[4..20]);
        assert_ne!(lib(&hashed[4..20]), hashed);
        assert_ne!(lib(&lookalike), hashed);
        // 写出与读回都落在索引目录里。
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("index");
        let kind = RootKind::Lib { uid: "../x".into() };
        let ix = Index::new(PathBuf::from("/r"), kind.clone());
        save(&dir, &ix).unwrap();
        assert!(!d.path().join("x.glix").exists());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        assert!(load(&dir, &kind, Path::new("/r")).is_some());
    }

    #[test]
    fn prune_keeps_newest_eight() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..12 {
            let ix = Index::new(PathBuf::from(format!("/d{i}")), RootKind::Dir);
            save(d.path(), &ix).unwrap();
            let f = d.path().join(file_name(&ix.kind, &ix.root));
            let t = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1000 + i);
            std::fs::File::options()
                .write(true)
                .open(&f)
                .unwrap()
                .set_modified(t)
                .unwrap();
        }
        let lib = Index::new(PathBuf::from("/l"), RootKind::Lib { uid: "z".into() });
        save(d.path(), &lib).unwrap();
        prune_dirs(d.path(), 8);
        let dirs: Vec<_> = std::fs::read_dir(d.path())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("dir-"))
            .collect();
        assert_eq!(dirs.len(), 8);
        // 留下的是最新的 4..12。
        for i in 0..4 {
            let n = file_name(&RootKind::Dir, Path::new(&format!("/d{i}")));
            assert!(!d.path().join(n).exists());
        }
        assert!(d.path().join("lib-z.glix").exists());
    }

    #[test]
    fn five_thousand_records_under_300_bytes_each() {
        let d = tempfile::tempdir().unwrap();
        let mut ix = Index::new(PathBuf::from("/photos"), RootKind::Dir);
        ix.cameras = vec!["Canon".into()];
        for i in 0..5000u32 {
            let mut r = Rec::listed(
                &format!("2024/trip/IMG_{i:05}.jpg"),
                3_000_000,
                1_700_000_000_000,
            );
            r.w = 4000;
            r.h = 3000;
            r.shot_ms = Some(1_700_000_000_000);
            r.fmt = Some(Fmt::Jpeg);
            r.camera = 1;
            r.colors = vec![([1, 2, 3], 20); 6];
            r.hash = Some((i as u64, 7));
            r.blake = Some([1; 16]);
            r.stage = Stage::Featured;
            ix.upsert(r);
        }
        let n = save(d.path(), &ix).unwrap();
        assert!(n / 5000 < 300, "{}", n / 5000);
        assert_eq!(load(d.path(), &ix.kind, &ix.root).unwrap().recs.len(), 5000);
    }
}
