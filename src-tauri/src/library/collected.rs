//! 登记收件进程写下的待登记记录（设计 8 节）：补来源与标签，标注写盘成功后才删记录文件。

use super::follow;
use super::model::{LibraryId, RETENTION_MS, Record, add_tags, normalize_tag};
use super::state::{LibState, Worker, now_ms};
use crate::collect::queue::{QueueRecord, RecordKind};
use std::path::{Path, PathBuf};

/// 应用了的 `new` 记录（供撤销与收集箱计数）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollectedNew {
    pub path: PathBuf,
    pub group: String,
    pub live: bool,
    pub lib: LibraryId,
}

/// 记录文件已处理完：删掉。已经不在算成功（另一次送来时删过了）；
/// 其余失败记一行日志并返回 `false`。
fn remove_queue_file(p: &Path) -> bool {
    match std::fs::remove_file(p) {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
        Err(e) => {
            eprintln!("collect: 删不掉待登记记录 {}: {e}", file_label(p));
            false
        }
    }
}

/// 日志里只写文件名，不写完整路径。
fn file_label(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// 这条记录不该落到标注里：指向 `.glance` 里面，或不是支持的图片。
fn refused_key(key: &str, path: &Path) -> bool {
    let first = key.split('/').next().unwrap_or("");
    first.eq_ignore_ascii_case(super::state::GLANCE_DIR)
        || !crate::catalog::scan::is_image_path(path)
}

/// 这条记录应用后的标注；与原来一样时返回 `None`。离开项当作没有记录（与手动改标注一致）。
fn collected_record(cur: Option<&Record>, rec: &QueueRecord, now: i64) -> Option<Record> {
    let old = cur
        .filter(|r| r.gone.is_none())
        .cloned()
        .unwrap_or_default();
    let mut new = old.clone();
    match rec.kind {
        RecordKind::New => new.source = Some(rec.source.clone()),
        // 已有来源时保留第一次的出处（设计者定）。
        RecordKind::Existing => {
            if new.source.is_none() {
                new.source = Some(rec.source.clone());
            }
        }
    }
    let tags: Vec<String> = rec.tags.iter().filter_map(|t| normalize_tag(t)).collect();
    // `add_tags` 按 A 的规则去重（全角与大小写不敏感），并在 50 个处停下。
    add_tags(&mut new, &tags);
    if new == old {
        return None;
    }
    new.t = now;
    Some(new)
}

impl Worker {
    /// 应用一批待登记记录（设计 8 节）。改了标注的记录文件留到这个库写盘成功后才删；
    /// 库离线、只读或未就绪时什么也不做，记录留着，下次再送来（启动、监听、定时检查）时重试。
    /// 返回在线的库里、文件仍在的 `new` 记录。
    pub fn apply_collected(
        &mut self,
        items: Vec<(PathBuf, QueueRecord)>,
        live: bool,
    ) -> Vec<CollectedNew> {
        let mut out = Vec::new();
        let mut keys: Vec<(LibraryId, String)> = Vec::new();
        let mut tags_changed = false;
        let mut libs_changed = false;
        let now = now_ms();
        for (qpath, rec) in items {
            // 已应用、等写盘的同一份，或已删掉的迟到的一份：不再应用。
            // 删不掉的那一份也不再应用：再应用可能把用户之后去掉的标签加回来。
            if self.applied.contains(&qpath) || self.stuck.contains(&qpath) || !qpath.is_file() {
                continue;
            }
            // 按路径找库（uid 只是收件时的参考：库可能被移除后重新登记成新号）。
            let Some((i, key)) = follow::locate(&self.libs, &rec.path) else {
                if self
                    .libs
                    .iter()
                    .any(|l| super::paths::contains(&l.root, &rec.path))
                {
                    // 在某个素材库里但换不成合规的键：留着，不按 30 天规则删。
                    if self.warned.insert(qpath.clone()) {
                        eprintln!(
                            "collect: 待登记记录 {} 指向的文件名不能作为标注键，保留",
                            file_label(&qpath)
                        );
                    }
                } else if rec.ms < now - RETENTION_MS {
                    remove_queue_file(&qpath);
                }
                continue;
            };
            if refused_key(&key, &rec.path) {
                eprintln!(
                    "collect: 待登记记录 {} 指向 .glance 或不是图片，丢弃",
                    file_label(&qpath)
                );
                remove_queue_file(&qpath);
                continue;
            }
            if self.meta[i].state != LibState::Ready {
                continue;
            }
            if !self.libs[i].root.is_dir() {
                // 根目录不在：改为离线，不能把“文件不在”当真。
                self.set_state(i, LibState::Offline);
                libs_changed = true;
                continue;
            }
            if !rec.path.is_file() {
                remove_queue_file(&qpath);
                continue;
            }
            let id = self.libs[i].id;
            if rec.kind == RecordKind::New {
                out.push(CollectedNew {
                    path: rec.path.clone(),
                    group: rec.group.clone(),
                    live,
                    lib: id,
                });
            }
            let Some(new) = collected_record(self.libs[i].items.get(&key), &rec, now) else {
                // 本批前面的改动到循环结束才标脏，所以另看 `keys`。
                if self.meta[i].dirty || keys.iter().any(|(l, _)| *l == id) {
                    // 内存里已有这些内容但还没落盘（可能正来自上一条待删的记录）：
                    // 跟着这次写盘一起删，免得写失败后退出时它的来源与标签无处可找。
                    self.meta[i].collect_pending.push(qpath.clone());
                    self.applied.insert(qpath);
                } else if !remove_queue_file(&qpath) {
                    // 内容已在库里：删不掉也别再应用。
                    self.stuck.insert(qpath);
                }
                continue;
            };
            if new.tags
                != self.libs[i]
                    .items
                    .get(&key)
                    .map(|r| r.tags.clone())
                    .unwrap_or_default()
            {
                tags_changed = true;
            }
            // 这个键上若是等着认回的离开项，先改存到别名键，别被覆盖。
            let mut aside = Vec::new();
            follow::preserve_gone(&mut self.libs, i, &key, &mut aside);
            self.libs[i].items.insert(key.clone(), new);
            keys.extend(aside);
            keys.push((id, key));
            self.meta[i].collect_pending.push(qpath.clone());
            self.applied.insert(qpath);
        }
        keys.dedup();
        self.touched(&keys, tags_changed);
        if libs_changed {
            self.emit_libraries();
        }
        out
    }

    /// 标注已写盘：删掉这个库待删的记录文件。
    pub(super) fn drop_collected(&mut self, i: usize) {
        for p in std::mem::take(&mut self.meta[i].collect_pending) {
            if !remove_queue_file(&p) {
                self.stuck.insert(p.clone());
            }
            self.applied.remove(&p);
        }
    }

    /// 内存里的改动作废（库转为只读）：记录文件留着，下次再送来时重新应用。
    pub(super) fn release_collected(&mut self, i: usize) {
        for p in std::mem::take(&mut self.meta[i].collect_pending) {
            self.applied.remove(&p);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::catalog::registry::Registry;
    use crate::collect::queue::{self, QueueRecord, RecordKind};
    use crate::library::model::Source;
    use crate::library::state::Worker;
    use crate::library::store;
    use crate::library::worker::testkit::Fx;
    use crate::library::{AddPath, EditOp, LibraryEvent, NoticeCode};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::Duration;

    const SEC2: Duration = Duration::from_secs(2);
    const DAY_MS: i64 = 86_400_000;

    fn now_ms() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64
    }

    fn src(page: &str, ms: i64) -> Source {
        Source {
            page: page.into(),
            title: "页面".into(),
            image: "https://e.com/a.png".into(),
            collected_ms: ms,
        }
    }

    fn rec(kind: RecordKind, path: &Path, page: &str, tags: &[&str], ms: i64) -> QueueRecord {
        QueueRecord {
            v: 1,
            kind,
            path: path.to_path_buf(),
            lib: String::new(),
            group: "g1".into(),
            source: src(page, ms),
            tags: tags.iter().map(|s| s.to_string()).collect(),
            ms,
        }
    }

    fn config(fx: &Fx) -> PathBuf {
        fx.base.join("config")
    }

    /// 写一条记录并读回成 `collected` 要的形状。
    fn enqueue(fx: &Fx, r: &QueueRecord) -> (PathBuf, QueueRecord) {
        let p = queue::write_record(&config(fx), r).unwrap();
        (p, r.clone())
    }

    #[test]
    fn new_record_sets_source_and_tags() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        let id = fx.img("lib/a.png", b"a");
        let ms = now_ms();
        let item = enqueue(
            &fx,
            &rec(
                RecordKind::New,
                &lib.join("a.png"),
                "https://e.com/p",
                &[" 角色 "],
                ms,
            ),
        );
        let q = item.0.clone();
        fx.h.collected(vec![item], true);
        let a = fx.h.get(id).unwrap();
        assert_eq!(a.tags, vec!["角色"]);
        assert_eq!(a.source, Some(src("https://e.com/p", ms)));
        fx.h.flush(SEC2);
        assert!(!q.exists());
        let r = &fx.items(&lib)["a.png"];
        assert_eq!(r.tags, vec!["角色"]);
        assert_eq!(r.source.as_ref().unwrap().page, "https://e.com/p");
    }

    #[test]
    fn write_failure_keeps_queue() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        let id = fx.img("lib/a.png", b"a");
        // 登记后把 .glance 换成一个普通文件：库仍就绪，写盘必然失败。
        let glance = lib.join(".glance");
        fs::remove_dir_all(&glance).unwrap();
        fs::write(&glance, b"not a dir").unwrap();
        let item = enqueue(
            &fx,
            &rec(
                RecordKind::New,
                &lib.join("a.png"),
                "https://e.com/p",
                &["x"],
                now_ms(),
            ),
        );
        let q = item.0.clone();
        fx.h.collected(vec![item], true);
        assert_eq!(fx.tags_of(id), vec!["x"]);
        fx.h.flush(SEC2);
        assert!(q.exists(), "写盘失败不得删待登记记录");
        assert!(fx.events().iter().any(|e| matches!(
            e,
            LibraryEvent::Notice {
                code: NoticeCode::WriteFailed,
                ..
            }
        )));
    }

    #[test]
    fn offline_library_keeps_queue() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        let id = fx.img("lib/a.png", b"a");
        let away = fx.base.join("away");
        fs::rename(&lib, &away).unwrap();
        let item = enqueue(
            &fx,
            &rec(
                RecordKind::New,
                &lib.join("a.png"),
                "https://e.com/p",
                &["x"],
                now_ms(),
            ),
        );
        let q = item.0.clone();
        fx.h.collected(vec![item.clone()], true);
        fx.h.flush(SEC2);
        assert!(q.exists(), "库离线时记录保留");
        // 库回来后重新送来：没有记成“已应用”，这次生效。
        fs::rename(&away, &lib).unwrap();
        fx.h.poke();
        fx.h.collected(vec![item], false);
        assert_eq!(fx.tags_of(id), vec!["x"]);
        fx.h.flush(SEC2);
        assert!(!q.exists());
        assert_eq!(fx.items(&lib)["a.png"].tags, vec!["x"]);
    }

    #[test]
    fn existing_keeps_old_source_adds_tags() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        let id = fx.img("lib/a.png", b"a");
        let p = lib.join("a.png");
        let first = enqueue(
            &fx,
            &rec(RecordKind::New, &p, "https://e.com/first", &["甲"], 1000),
        );
        fx.h.collected(vec![first], true);
        let again = enqueue(
            &fx,
            &rec(
                RecordKind::Existing,
                &p,
                "https://e.com/second",
                &["甲", "乙"],
                2000,
            ),
        );
        fx.h.collected(vec![again], true);
        let a = fx.h.get(id).unwrap();
        assert_eq!(a.source.unwrap().page, "https://e.com/first");
        assert_eq!(a.tags, vec!["甲", "乙"]);

        // 还没有来源的图：existing 补上来源。
        let id_b = fx.img("lib/b.png", b"b");
        fx.tag(&[id_b], &["旧"]);
        let b = enqueue(
            &fx,
            &rec(
                RecordKind::Existing,
                &lib.join("b.png"),
                "https://e.com/b",
                &[],
                3000,
            ),
        );
        fx.h.collected(vec![b], true);
        let b = fx.h.get(id_b).unwrap();
        assert_eq!(b.source.unwrap().page, "https://e.com/b");
        assert_eq!(b.tags, vec!["旧"]);
    }

    #[test]
    fn missing_file_drops_record() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        let item = enqueue(
            &fx,
            &rec(
                RecordKind::New,
                &lib.join("gone.png"),
                "https://e.com/p",
                &["x"],
                now_ms(),
            ),
        );
        let q = item.0.clone();
        fx.h.collected(vec![item], true);
        fx.h.flush(SEC2);
        assert!(!q.exists());
        assert!(fx.items(&lib).get("gone.png").is_none());
    }

    #[test]
    fn unregistered_recent_kept_old_dropped() {
        let fx = Fx::new();
        let outside = fx.dir("elsewhere");
        fx.img("elsewhere/a.png", b"a");
        let p = outside.join("a.png");
        let recent = enqueue(
            &fx,
            &rec(RecordKind::New, &p, "https://e.com/p", &[], now_ms()),
        );
        let old = enqueue(
            &fx,
            &rec(
                RecordKind::New,
                &p,
                "https://e.com/p",
                &[],
                now_ms() - 31 * DAY_MS,
            ),
        );
        let (qr, qo) = (recent.0.clone(), old.0.clone());
        fx.h.collected(vec![recent, old], false);
        fx.h.flush(SEC2);
        assert!(qr.exists());
        assert!(!qo.exists());
    }

    #[test]
    fn duplicate_delivery_applied_once() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        let id = fx.img("lib/a.png", b"a");
        let item = enqueue(
            &fx,
            &rec(
                RecordKind::New,
                &lib.join("a.png"),
                "https://e.com/p",
                &["x"],
                now_ms(),
            ),
        );
        let q = item.0.clone();
        fx.h.collected(vec![item.clone()], true);
        // 用户在两次之间去掉了标签：第二次送来不应再加回来。
        fx.h.edit(
            vec![id],
            EditOp::Tags {
                add: Vec::new(),
                remove: vec!["x".into()],
            },
        );
        fx.h.collected(vec![item.clone()], true);
        assert!(fx.tags_of(id).is_empty());
        fx.h.flush(SEC2);
        assert!(!q.exists());
        // 删掉之后迟到的同一批：文件已不在，什么也不做、不出错。
        fx.h.collected(vec![item], true);
        assert!(fx.tags_of(id).is_empty());
        fx.h.flush(SEC2);
        assert!(fx.items(&lib)["a.png"].tags.is_empty());
    }

    #[test]
    fn no_change_deletes_immediately() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        let id = fx.img("lib/a.png", b"a");
        let p = lib.join("a.png");
        let first = enqueue(
            &fx,
            &rec(RecordKind::New, &p, "https://e.com/p", &["x"], 1000),
        );
        fx.h.collected(vec![first], true);
        fx.h.flush(SEC2);
        let main = lib.join(".glance").join(store::FILE);
        let before = fs::read(&main).unwrap();
        let mtime = fs::metadata(&main).unwrap().modified().unwrap();

        let same = enqueue(
            &fx,
            &rec(RecordKind::Existing, &p, "https://e.com/q", &["X"], 2000),
        );
        let q = same.0.clone();
        fx.h.collected(vec![same], true);
        // 同步一下：get 排在 collected 之后。
        assert_eq!(fx.tags_of(id), vec!["x"]);
        assert!(!q.exists(), "无改动时立即删记录");
        fx.h.flush(SEC2);
        assert_eq!(fs::read(&main).unwrap(), before);
        assert_eq!(fs::metadata(&main).unwrap().modified().unwrap(), mtime);
    }

    #[test]
    fn tags_capped_at_fifty() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        let id = fx.img("lib/a.png", b"a");
        let many: Vec<String> = (0..60).map(|i| format!("t{i}")).collect();
        let refs: Vec<&str> = many.iter().map(String::as_str).collect();
        let item = enqueue(
            &fx,
            &rec(
                RecordKind::New,
                &lib.join("a.png"),
                "https://e.com/p",
                &refs,
                now_ms(),
            ),
        );
        fx.h.collected(vec![item], true);
        assert_eq!(fx.tags_of(id).len(), 50);
    }

    /// 同步的工作线程（不起线程）：Fx 的线程在有指纹要补时会立刻写盘，测不了“写盘前”。
    fn sync_worker() -> (tempfile::TempDir, PathBuf, Worker) {
        let tmp = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(tmp.path()).unwrap();
        fs::create_dir_all(base.join("home")).unwrap();
        fs::create_dir_all(base.join("lib")).unwrap();
        let mut w = Worker::new(
            base.join("config"),
            base.join("home"),
            vec![base.join("config")],
            Arc::new(Registry::default()),
            true,
            Box::new(|_| {}),
        );
        w.load_all();
        w.add(base.join("lib")).unwrap();
        fs::write(base.join("lib/a.png"), b"a").unwrap();
        (tmp, base, w)
    }

    #[test]
    fn queue_kept_until_written() {
        let (_tmp, base, mut w) = sync_worker();
        let lib = base.join("lib");
        let r = rec(
            RecordKind::New,
            &lib.join("a.png"),
            "https://e.com/p",
            &["x"],
            now_ms(),
        );
        let q = queue::write_record(&base.join("config"), &r).unwrap();
        let out = w.apply_collected(vec![(q.clone(), r)], true);
        assert_eq!(out.len(), 1);
        assert_eq!((out[0].group.as_str(), out[0].live), ("g1", true));
        assert_eq!(w.libs[0].items["a.png"].tags, vec!["x"]);
        assert!(q.exists());
        assert!(w.applied.contains(&q));
        let main = lib.join(".glance").join(store::FILE);
        assert!(!fs::read_to_string(&main).unwrap().contains("e.com/p"));
        w.write_dirty(true);
        assert!(!q.exists());
        assert!(w.applied.is_empty());
        assert!(fs::read_to_string(&main).unwrap().contains("e.com/p"));
    }

    #[test]
    fn offline_record_not_marked_applied() {
        let (_tmp, base, mut w) = sync_worker();
        let lib = base.join("lib");
        let r = rec(
            RecordKind::New,
            &lib.join("a.png"),
            "https://e.com/p",
            &["x"],
            now_ms(),
        );
        let q = queue::write_record(&base.join("config"), &r).unwrap();
        fs::rename(&lib, base.join("away")).unwrap();
        assert!(w.apply_collected(vec![(q.clone(), r)], true).is_empty());
        assert!(q.exists());
        assert!(!w.applied.contains(&q));
    }

    #[test]
    fn no_change_on_unwritten_state_waits_for_write() {
        let (_tmp, base, mut w) = sync_worker();
        let p = base.join("lib/a.png");
        let cfg = base.join("config");
        let r1 = rec(RecordKind::New, &p, "https://e.com/p", &["x"], 1000);
        // 第二条的内容已被第一条带进内存，但第一条还没落盘。
        let r2 = rec(RecordKind::Existing, &p, "https://e.com/q", &["x"], 2000);
        let q1 = queue::write_record(&cfg, &r1).unwrap();
        let q2 = queue::write_record(&cfg, &r2).unwrap();
        w.apply_collected(vec![(q1.clone(), r1), (q2.clone(), r2)], true);
        assert!(q1.exists() && q2.exists());
        w.write_dirty(true);
        assert!(!q1.exists() && !q2.exists());
    }

    #[test]
    fn turned_read_only_before_write_keeps_queue() {
        let (_tmp, base, mut w) = sync_worker();
        let lib = base.join("lib");
        let r = rec(
            RecordKind::New,
            &lib.join("a.png"),
            "https://e.com/p",
            &["x"],
            now_ms(),
        );
        let q = queue::write_record(&base.join("config"), &r).unwrap();
        w.apply_collected(vec![(q.clone(), r)], true);
        assert!(w.applied.contains(&q));
        // 写盘前别的机器写出了更新的格式：内存里的改动作废，记录必须留着、可以再试。
        let newer = r#"{"format":2,"uid":"u","items":{},"extra":1}"#;
        fs::write(lib.join(".glance").join(store::FILE), newer).unwrap();
        w.write_dirty(true);
        assert!(q.exists());
        assert!(!w.applied.contains(&q));
    }

    #[cfg(unix)]
    #[test]
    fn undeletable_queue_file_is_not_reapplied() {
        use std::os::unix::fs::PermissionsExt;
        let (_tmp, base, mut w) = sync_worker();
        let lib = base.join("lib");
        let r = rec(
            RecordKind::New,
            &lib.join("a.png"),
            "https://e.com/p",
            &["x"],
            now_ms(),
        );
        let q = queue::write_record(&base.join("config"), &r).unwrap();
        w.apply_collected(vec![(q.clone(), r.clone())], true);
        let qdir = q.parent().unwrap().to_path_buf();
        fs::set_permissions(&qdir, fs::Permissions::from_mode(0o555)).unwrap();
        w.write_dirty(true);
        fs::set_permissions(&qdir, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(q.exists(), "删不掉的记录文件仍在");
        assert!(w.stuck.contains(&q));
        assert!(!w.applied.contains(&q));
        // 用户随后去掉了标签；再扫到这份记录不能把标签加回来。
        w.libs[0].items.get_mut("a.png").unwrap().tags.clear();
        assert!(w.apply_collected(vec![(q.clone(), r)], false).is_empty());
        assert!(w.libs[0].items["a.png"].tags.is_empty());
    }

    #[test]
    fn glance_dir_and_non_image_records_dropped() {
        let (_tmp, base, mut w) = sync_worker();
        let lib = base.join("lib");
        fs::write(lib.join("notes.txt"), b"t").unwrap();
        fs::write(lib.join(".glance").join("x.png"), b"x").unwrap();
        let cfg = base.join("config");
        let mut items = Vec::new();
        for p in [
            lib.join(".glance").join("x.png"),
            lib.join(".GLANCE").join("x.png"),
            lib.join("notes.txt"),
        ] {
            let r = rec(RecordKind::New, &p, "https://e.com/p", &["x"], now_ms());
            items.push((queue::write_record(&cfg, &r).unwrap(), r));
        }
        let qs: Vec<PathBuf> = items.iter().map(|(q, _)| q.clone()).collect();
        assert!(w.apply_collected(items, true).is_empty());
        for q in &qs {
            assert!(!q.exists(), "{q:?}");
        }
        assert!(w.libs[0].items.is_empty());
        assert!(!w.meta[0].dirty);
    }

    #[cfg(unix)]
    #[test]
    fn invalid_key_inside_library_kept_without_age_rule() {
        let (_tmp, base, mut w) = sync_worker();
        let p = base.join("lib").join("a\\b.png");
        fs::write(&p, b"a").unwrap();
        let r = rec(
            RecordKind::New,
            &p,
            "https://e.com/p",
            &["x"],
            now_ms() - 31 * DAY_MS,
        );
        let q = queue::write_record(&base.join("config"), &r).unwrap();
        assert!(
            w.apply_collected(vec![(q.clone(), r.clone())], true)
                .is_empty()
        );
        assert!(q.exists(), "库里的记录不按 30 天规则删");
        assert!(w.libs[0].items.is_empty());
        // 再送一次：照样保留（只记一行日志）。
        w.apply_collected(vec![(q.clone(), r)], false);
        assert!(q.exists());
    }
}
