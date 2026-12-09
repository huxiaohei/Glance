//! 登记收件进程写下的待登记记录（设计 8 节）：补来源与标签，标注写盘成功后才删记录文件。

use super::follow;
use super::model::{LibraryId, RETENTION_MS, Record, add_tags, normalize_tag};
use super::paths;
use super::state::{LibState, Worker, now_ms};
use super::types::{LibraryEvent, NoticeCode};
use crate::collect::queue::{QueueRecord, RecordKind};
use crate::fileops::undo::Step;
use crate::state::session::InboxUnread;
use std::path::{Path, PathBuf};

/// 应用了的 `new` 记录（供撤销与收集箱计数）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollectedNew {
    /// 待登记记录文件。
    pub queue: PathBuf,
    pub path: PathBuf,
    pub group: String,
    pub live: bool,
    /// 记录写下的时刻。
    pub ms: i64,
    pub lib: LibraryId,
}

/// `ms` 不早于本次启动时刻的记录是运行中新到的（逐条判断，不按批）。
pub fn is_live(rec: &QueueRecord, started_ms: i64) -> bool {
    rec.ms >= started_ms
}

/// 运行中收到的图只在写下后这么久之内登记时记撤销；更晚才登记的（库离线、漏了监听）
/// 不记，免得顶掉用户在这期间做的最近一步。
pub const UNDO_WINDOW_MS: i64 = 30_000;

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
        started_ms: i64,
    ) -> Vec<CollectedNew> {
        let mut out = Vec::new();
        let mut keys: Vec<(LibraryId, String)> = Vec::new();
        let mut tags_changed = false;
        let mut libs_changed = false;
        let mut landed: Vec<PathBuf> = Vec::new();
        // 收到的图直接告诉索引线程，不等监听（与监听重复的靠大小与修改时间去重）。
        let mut hinted: Vec<crate::catalog::reconcile::FsHint> = Vec::new();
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
            hinted.push(crate::catalog::reconcile::FsHint::Touched(rec.path.clone()));
            let id = self.libs[i].id;
            if rec.kind == RecordKind::New {
                out.push(CollectedNew {
                    queue: qpath.clone(),
                    path: rec.path.clone(),
                    group: rec.group.clone(),
                    live: is_live(&rec, started_ms),
                    ms: rec.ms,
                    lib: id,
                });
            }
            let Some(new) = collected_record(self.libs[i].items.get(&key), &rec, now) else {
                // 本批前面的改动到循环结束才标脏，所以另看 `keys`。
                if self.meta[i].dirty || keys.iter().any(|(l, _)| *l == id) {
                    // 内存里已有这些内容但还没落盘（可能正来自上一条待删的记录）：
                    // 跟着这次写盘一起删，免得写失败后退出时它的来源与标签无处可找。
                    self.pend(i, qpath, &rec);
                } else if !remove_queue_file(&qpath) {
                    // 内容已在库里：删不掉也别再应用。
                    self.stuck.insert(qpath);
                } else if rec.kind == RecordKind::New {
                    // 上次写盘成功、删记录前退出了：这时才算落进收集箱。
                    landed.push(rec.path.clone());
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
            self.pend(i, qpath, &rec);
        }
        keys.dedup();
        self.touched(&keys, tags_changed);
        if libs_changed {
            self.emit_libraries();
        }
        self.count_landed(&landed);
        if let Some(search) = &self.search {
            search.hints(hinted);
        }
        out
    }

    /// 记下等第 `i` 个库写盘后才删的记录文件；`new` 记录另记图片路径，删掉时算收集箱计数。
    fn pend(&mut self, i: usize, qpath: PathBuf, rec: &QueueRecord) {
        if rec.kind == RecordKind::New {
            self.pending_new.insert(qpath.clone(), rec.path.clone());
        }
        self.meta[i].collect_pending.push(qpath.clone());
        self.applied.insert(qpath);
    }

    /// 应用一批记录，并为运行中新到的 `new` 记录记撤销（同一 `group` 并成一步）。
    /// 撤销日志里最新一步仍是同一批时并进去；同一份记录文件这次运行里只记一次
    /// （改动作废后再送来、再应用时不再记）。启动前的积压不记。
    pub fn collected(&mut self, items: Vec<(PathBuf, QueueRecord)>, started_ms: i64) {
        let now = now_ms();
        for c in self.apply_collected(items, started_ms) {
            if c.live && now - c.ms <= UNDO_WINDOW_MS && self.undo_recorded.insert(c.queue) {
                self.undo
                    .record_collect(&c.group, vec![Step::Trash(c.path)]);
            }
        }
    }

    // ---------- 收集箱计数（设计 8 节） ----------

    /// 默认素材库的 uid 与收集箱目录。
    pub(super) fn inbox_dir(&self) -> Option<(String, PathBuf)> {
        let uid = self.list.default.clone()?;
        let i = self.meta.iter().position(|m| m.uid == uid)?;
        let dir = self.libs[i].root.join(self.inbox());
        Some((uid, dir))
    }

    /// 两个目录是同一个（规范化后按组件比较；Windows 上不分大小写）。
    fn same_dir(a: &Path, b: &Path) -> bool {
        let n = |p: &Path| paths::norm(p).unwrap_or_else(|_| p.to_path_buf());
        let (a, b) = (n(a), n(b));
        paths::contains(&a, &b) && paths::contains(&b, &a)
    }

    /// 文件夹改名与删除要保护的目录：全部已登记素材库的根（含离线的）加默认库的收集箱目录。不新建收集箱。
    pub fn guarded_dirs(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = self.libs.iter().map(|l| l.root.clone()).collect();
        if let Some((_, inbox)) = self.inbox_dir() {
            out.push(inbox);
        }
        out
    }

    /// 是不是默认库的收集箱目录本身。
    pub(super) fn is_inbox_dir(&self, dir: &Path) -> bool {
        self.inbox_dir()
            .is_some_and(|(_, inbox)| Self::same_dir(&inbox, dir))
    }

    /// 收集箱里还没看过的新图数；存的是别的库（默认库换过）时为 0。
    pub fn inbox_unread(&self) -> u32 {
        let Some((uid, _)) = self.inbox_dir() else {
            return 0;
        };
        self.session_store
            .inbox_unread()
            .filter(|u| u.lib == uid)
            .map_or(0, |u| u.count)
    }

    /// 这些新图的记录已删（标注已落盘）：落在默认库收集箱里的计数加一。
    fn count_landed(&mut self, images: &[PathBuf]) {
        if images.is_empty() {
            return;
        }
        let Some((uid, inbox)) = self.inbox_dir() else {
            return;
        };
        let n = images
            .iter()
            .filter(|p| p.parent().is_some_and(|d| Self::same_dir(d, &inbox)))
            .count() as u32;
        if n == 0 {
            return;
        }
        // 首页收集箱行的张数：打开过才有，之后收进来的照加（正开着收集箱也加）。
        if self.inbox_card().is_some_and(|c| c.count.is_some())
            && let Some(c) = self.list.inbox_card.as_mut()
        {
            c.count = c.count.map(|k| k + n as u64);
            self.save_list();
            self.emit_libraries();
        }
        // 正开着收集箱：用户眼前看得到新图，不计数（与打开时清零同一个判断）。
        if self
            .session
            .as_ref()
            .is_some_and(|(_, root)| Self::same_dir(root, &inbox))
        {
            return;
        }
        let count = self.inbox_unread().saturating_add(n);
        self.session_store
            .set_inbox_unread(Some(InboxUnread { lib: uid, count }));
        self.emit(LibraryEvent::Inbox { count });
    }

    /// 计数清零；`before` 是改动之前的计数（换默认库后已读不到原来的）。
    pub(super) fn reset_inbox(&mut self, before: u32) {
        if self.session_store.inbox_unread().is_some() {
            self.session_store.set_inbox_unread(None);
        }
        if before > 0 {
            self.emit(LibraryEvent::Inbox { count: 0 });
        }
    }

    /// 用户看过收集箱了。
    pub fn inbox_seen(&mut self) {
        let before = self.inbox_unread();
        self.reset_inbox(before);
    }

    /// 默认素材库的收集箱路径（没有就建）。没有默认库、库根目录不在或建不出来时为 `None`。
    pub fn inbox_path(&mut self) -> Option<PathBuf> {
        let uid = self.list.default.clone()?;
        let i = self.meta.iter().position(|m| m.uid == uid)?;
        if !matches!(self.meta[i].state, LibState::Ready | LibState::ReadOnly)
            || !self.libs[i].root.is_dir()
        {
            return None;
        }
        let name = self.inbox_name();
        match paths::ensure_inbox(&self.libs[i].root, &name) {
            Ok(dir) => Some(dir),
            Err(_) => {
                self.notice(NoticeCode::InboxFailed, i);
                None
            }
        }
    }

    /// 标注已写盘：删掉这个库待删的记录文件。
    pub(super) fn drop_collected(&mut self, i: usize) {
        let mut landed = Vec::new();
        for p in std::mem::take(&mut self.meta[i].collect_pending) {
            let image = self.pending_new.remove(&p);
            if !remove_queue_file(&p) {
                self.stuck.insert(p.clone());
            } else if let Some(image) = image {
                landed.push(image);
            }
            self.applied.remove(&p);
        }
        // 记录删掉时才计数：重启或改动作废后再送来的同一份不会算两次。
        self.count_landed(&landed);
    }

    /// 内存里的改动作废（库转为只读）：记录文件留着，下次再送来时重新应用。
    pub(super) fn release_collected(&mut self, i: usize) {
        for p in std::mem::take(&mut self.meta[i].collect_pending) {
            self.pending_new.remove(&p);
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
    /// 本次启动时刻：0 让所有记录都算运行中新到的，`i64::MAX` 让所有记录都算积压。
    const LIVE: i64 = 0;
    const BACKLOG: i64 = i64::MAX;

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
        fx.h.collected(vec![item], LIVE);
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
        fx.h.collected(vec![item], LIVE);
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
        fx.wait_counted();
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
        fx.h.collected(vec![item.clone()], LIVE);
        fx.h.flush(SEC2);
        assert!(q.exists(), "库离线时记录保留");
        // 库回来后重新送来：没有记成“已应用”，这次生效。
        fs::rename(&away, &lib).unwrap();
        fx.h.poke();
        fx.h.collected(vec![item], BACKLOG);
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
        fx.h.collected(vec![first], LIVE);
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
        fx.h.collected(vec![again], LIVE);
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
        fx.h.collected(vec![b], LIVE);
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
        fx.h.collected(vec![item], LIVE);
        fx.h.flush(SEC2);
        assert!(!q.exists());
        assert!(!fx.items(&lib).contains_key("gone.png"));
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
        fx.h.collected(vec![recent, old], BACKLOG);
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
        fx.h.collected(vec![item.clone()], LIVE);
        // 用户在两次之间去掉了标签：第二次送来不应再加回来。
        fx.h.edit(
            vec![id],
            EditOp::Tags {
                add: Vec::new(),
                remove: vec!["x".into()],
            },
        );
        fx.h.collected(vec![item.clone()], LIVE);
        assert!(fx.tags_of(id).is_empty());
        fx.h.flush(SEC2);
        assert!(!q.exists());
        // 删掉之后迟到的同一批：文件已不在，什么也不做、不出错。
        fx.h.collected(vec![item], LIVE);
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
        fx.h.collected(vec![first], LIVE);
        fx.h.flush(SEC2);
        let main = lib.join(".glance").join(store::FILE);
        let before = fs::read(&main).unwrap();
        let mtime = fs::metadata(&main).unwrap().modified().unwrap();

        let same = enqueue(
            &fx,
            &rec(RecordKind::Existing, &p, "https://e.com/q", &["X"], 2000),
        );
        let q = same.0.clone();
        fx.h.collected(vec![same], LIVE);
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
        fx.h.collected(vec![item], LIVE);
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
        let out = w.apply_collected(vec![(q.clone(), r)], LIVE);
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
    fn collected_file_is_hinted_to_the_index() {
        let (_tmp, base, mut w) = sync_worker();
        let (search, cap) = crate::search::Handle::capture();
        w.search = Some(search);
        let lib = base.join("lib");
        let r = rec(
            RecordKind::New,
            &lib.join("a.png"),
            "https://e.com/p",
            &["x"],
            now_ms(),
        );
        let q = queue::write_record(&base.join("config"), &r).unwrap();
        w.apply_collected(vec![(q, r)], LIVE);
        assert_eq!(
            cap.hints(),
            vec![vec![crate::catalog::reconcile::FsHint::Touched(
                lib.join("a.png")
            )]]
        );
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
        assert!(w.apply_collected(vec![(q.clone(), r)], LIVE).is_empty());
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
        w.apply_collected(vec![(q1.clone(), r1), (q2.clone(), r2)], LIVE);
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
        w.apply_collected(vec![(q.clone(), r)], LIVE);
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
        w.apply_collected(vec![(q.clone(), r.clone())], LIVE);
        let qdir = q.parent().unwrap().to_path_buf();
        fs::set_permissions(&qdir, fs::Permissions::from_mode(0o555)).unwrap();
        w.write_dirty(true);
        fs::set_permissions(&qdir, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(q.exists(), "删不掉的记录文件仍在");
        assert!(w.stuck.contains(&q));
        assert!(!w.applied.contains(&q));
        // 用户随后去掉了标签；再扫到这份记录不能把标签加回来。
        w.libs[0].items.get_mut("a.png").unwrap().tags.clear();
        assert!(w.apply_collected(vec![(q.clone(), r)], BACKLOG).is_empty());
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
        assert!(w.apply_collected(items, LIVE).is_empty());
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
            w.apply_collected(vec![(q.clone(), r.clone())], LIVE)
                .is_empty()
        );
        assert!(q.exists(), "库里的记录不按 30 天规则删");
        assert!(w.libs[0].items.is_empty());
        // 再送一次：照样保留（只记一行日志）。
        w.apply_collected(vec![(q.clone(), r)], BACKLOG);
        assert!(q.exists());
    }

    // ---------- 撤销与收集箱计数（Task 10） ----------

    use crate::fileops::undo::{OpKind, Step, UndoLog};
    use crate::library::model::LibraryId;
    use crate::state::session::{InboxUnread, SessionStore};

    fn grouped(kind: RecordKind, path: &Path, group: &str, ms: i64) -> QueueRecord {
        let mut r = rec(kind, path, "https://e.com/p", &[], ms);
        r.group = group.into();
        r
    }

    fn uid_of(lib: &Path) -> String {
        store::parse(&fs::read(lib.join(".glance").join(store::FILE)).unwrap())
            .unwrap()
            .uid
    }

    fn inbox_counts(fx: &Fx) -> Vec<u32> {
        fx.events()
            .into_iter()
            .filter_map(|e| match e {
                LibraryEvent::Inbox { count } => Some(count),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn live_new_records_one_undo_per_group() {
        let (_tmp, base, mut w) = sync_worker();
        let log = UndoLog::default();
        w.undo = log.clone();
        let lib = base.join("lib");
        fs::write(lib.join("b.png"), b"b").unwrap();
        let cfg = base.join("config");
        let mut items = Vec::new();
        for n in ["a.png", "b.png"] {
            let r = grouped(RecordKind::New, &lib.join(n), "page-1", now_ms());
            items.push((queue::write_record(&cfg, &r).unwrap(), r));
        }
        w.collected(items.clone(), LIVE);
        // 库转为只读、改动作废后同一批再送来：不再记第二遍。
        w.release_collected(0);
        w.collected(items, LIVE);
        let e = log.take().unwrap();
        assert_eq!(e.kind, OpKind::Collect);
        assert_eq!(
            e.steps,
            vec![
                Step::Trash(lib.join("a.png")),
                Step::Trash(lib.join("b.png"))
            ]
        );
        assert!(log.take().is_none());
    }

    #[test]
    fn backlog_records_no_undo() {
        let (_tmp, base, mut w) = sync_worker();
        let log = UndoLog::default();
        w.undo = log.clone();
        let r = grouped(RecordKind::New, &base.join("lib/a.png"), "page-1", now_ms());
        let q = queue::write_record(&base.join("config"), &r).unwrap();
        w.collected(vec![(q, r)], BACKLOG);
        assert_eq!(
            w.libs[0].items["a.png"].source.as_ref().unwrap().page,
            "https://e.com/p"
        );
        assert!(log.take().is_none());
    }

    #[test]
    fn live_decided_per_record() {
        let (_tmp, base, mut w) = sync_worker();
        let log = UndoLog::default();
        w.undo = log.clone();
        let lib = base.join("lib");
        for n in ["b.png", "c.png"] {
            fs::write(lib.join(n), n.as_bytes()).unwrap();
        }
        let cfg = base.join("config");
        let started = now_ms() - 1_000;
        let recs = [
            grouped(RecordKind::New, &lib.join("a.png"), "g", started - 1),
            grouped(RecordKind::New, &lib.join("b.png"), "g", started),
            grouped(RecordKind::Existing, &lib.join("c.png"), "g", started + 1),
        ];
        let items: Vec<(PathBuf, QueueRecord)> = recs
            .iter()
            .map(|r| (queue::write_record(&cfg, r).unwrap(), r.clone()))
            .collect();
        let out = w.apply_collected(items.clone(), started);
        let flags: Vec<bool> = out.iter().map(|c| c.live).collect();
        assert_eq!(flags, vec![false, true]);
        w.release_collected(0);
        w.collected(items, started);
        let e = log.take().unwrap();
        assert_eq!(e.steps, vec![Step::Trash(lib.join("b.png"))]);
    }

    #[test]
    fn late_application_records_no_undo() {
        let (_tmp, base, mut w) = sync_worker();
        let log = UndoLog::default();
        w.undo = log.clone();
        let lib = base.join("lib");
        fs::write(lib.join("b.png"), b"b").unwrap();
        let cfg = base.join("config");
        // 运行中写下、31 秒后才登记（库离线、漏了监听）：不记撤销。
        let late = grouped(RecordKind::New, &lib.join("a.png"), "g", now_ms() - 31_000);
        let q = queue::write_record(&cfg, &late).unwrap();
        w.collected(vec![(q, late)], LIVE);
        assert!(log.take().is_none());
        // 5 秒前写下的：照常记一步。
        let fresh = grouped(RecordKind::New, &lib.join("b.png"), "g", now_ms() - 5_000);
        let q = queue::write_record(&cfg, &fresh).unwrap();
        w.collected(vec![(q, fresh)], LIVE);
        let e = log.take().unwrap();
        assert_eq!(e.kind, OpKind::Collect);
        assert_eq!(e.steps, vec![Step::Trash(lib.join("b.png"))]);
    }

    #[test]
    fn inbox_count_increments_and_persists() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        let inbox = lib.join("收集箱");
        assert!(inbox.is_dir());
        fx.img("lib/收集箱/a.png", b"a");
        fx.img("lib/收集箱/b.png", b"b");
        fx.img("lib/other/c.png", b"c");
        let items: Vec<(PathBuf, QueueRecord)> = [
            inbox.join("a.png"),
            inbox.join("b.png"),
            lib.join("other/c.png"),
        ]
        .iter()
        .map(|p| enqueue(&fx, &grouped(RecordKind::New, p, "g", now_ms())))
        .collect();
        fx.h.collected(items, BACKLOG);
        fx.h.flush(SEC2);
        assert_eq!(fx.h.inbox_unread(), 2);
        assert_eq!(inbox_counts(&fx).last(), Some(&2));
        let want = Some(InboxUnread {
            lib: uid_of(&lib),
            count: 2,
        });
        assert_eq!(fx.session.inbox_unread(), want);
        assert_eq!(SessionStore::load(&config(&fx)).inbox_unread(), want);
        // 同一张图又被收了一次（命中已有）：不再计数。
        let again = enqueue(
            &fx,
            &grouped(RecordKind::Existing, &inbox.join("a.png"), "g", now_ms()),
        );
        fx.h.collected(vec![again], LIVE);
        fx.h.flush(SEC2);
        assert_eq!(fx.h.inbox_unread(), 2);
    }

    #[test]
    fn inbox_counted_once_after_write_even_if_reapplied() {
        let (_tmp, base, mut w) = sync_worker();
        let inbox = base.join("lib").join("收集箱");
        assert!(inbox.is_dir());
        fs::write(inbox.join("n.png"), b"n").unwrap();
        let r = grouped(RecordKind::New, &inbox.join("n.png"), "g", now_ms());
        let q = queue::write_record(&base.join("config"), &r).unwrap();
        w.collected(vec![(q.clone(), r.clone())], LIVE);
        assert_eq!(w.inbox_unread(), 0, "写盘成功前不计数");
        // 改动作废后再送来：只在最终删掉记录时计一次。
        w.release_collected(0);
        w.collected(vec![(q.clone(), r.clone())], LIVE);
        w.write_dirty(true);
        assert!(!q.exists());
        assert_eq!(w.inbox_unread(), 1);
        // 迟到的同一份（文件已删）：不再计数。
        w.collected(vec![(q, r)], LIVE);
        w.write_dirty(true);
        assert_eq!(w.inbox_unread(), 1);
    }

    fn put_in_inbox(fx: &Fx, inbox: &Path, name: &str) {
        fx.img(&format!("lib/收集箱/{name}"), name.as_bytes());
        let item = enqueue(
            fx,
            &grouped(RecordKind::New, &inbox.join(name), "g", now_ms()),
        );
        fx.h.collected(vec![item], LIVE);
        fx.h.flush(SEC2);
    }

    #[test]
    fn landed_images_bump_inbox_card_count() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        let inbox = lib.join("收集箱");
        put_in_inbox(&fx, &inbox, "a.png");
        assert_eq!(
            fx.h.list()[0].inbox.clone().unwrap().count,
            None,
            "没打开过就不知道张数"
        );
        fx.h.note_thumbs(inbox.clone(), Vec::new(), 2);
        put_in_inbox(&fx, &inbox, "b.png");
        assert_eq!(fx.h.list()[0].inbox.clone().unwrap().count, Some(3));
        // 正开着收集箱时不计未读，张数照样加。
        fx.h.session_opened(1, inbox.clone(), true, Vec::new());
        put_in_inbox(&fx, &inbox, "c.png");
        assert_eq!(fx.h.list()[0].inbox.clone().unwrap().count, Some(4));
    }

    #[test]
    fn inbox_counts_after_session_superseded() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        let inbox = lib.join("收集箱");
        fx.h.session_opened(1, inbox.clone(), true, Vec::new());
        fx.h.session_closed(2);
        put_in_inbox(&fx, &inbox, "a.png");
        assert_eq!(fx.h.inbox_unread(), 1);
    }

    #[test]
    fn late_close_ignored() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        let inbox = lib.join("收集箱");
        fx.h.session_opened(3, inbox.clone(), true, Vec::new());
        fx.h.session_closed(2);
        put_in_inbox(&fx, &inbox, "a.png");
        assert_eq!(fx.h.inbox_unread(), 0);
    }

    #[test]
    fn inbox_cleared_on_open_and_seen() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        let inbox = lib.join("收集箱");
        let put = |name: &str| {
            fx.img(&format!("lib/收集箱/{name}"), name.as_bytes());
            let item = enqueue(
                &fx,
                &grouped(RecordKind::New, &inbox.join(name), "g", now_ms()),
            );
            fx.h.collected(vec![item], LIVE);
            fx.h.flush(SEC2);
        };
        put("a.png");
        put("b.png");
        assert_eq!(fx.h.inbox_unread(), 2);
        // 打开的是别的目录：不清零。
        fx.h.session_opened(1, lib.clone(), true, Vec::new());
        assert_eq!(fx.h.inbox_unread(), 2);
        fx.h.session_opened(2, inbox.clone(), true, Vec::new());
        assert_eq!(fx.h.inbox_unread(), 0);
        assert_eq!(inbox_counts(&fx).last(), Some(&0));
        assert_eq!(fx.session.inbox_unread().map_or(0, |u| u.count), 0);
        // 会话根就是收集箱：新来的不计数。
        put("c.png");
        assert_eq!(fx.h.inbox_unread(), 0);
        // 换去别的目录后又会计数。
        fx.h.session_opened(3, lib.clone(), true, Vec::new());
        put("d.png");
        assert_eq!(fx.h.inbox_unread(), 1);
        fx.h.inbox_seen();
        assert_eq!(fx.h.inbox_unread(), 0);
        assert_eq!(inbox_counts(&fx).last(), Some(&0));
    }

    #[test]
    fn inbox_cleared_on_default_change() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        let other = fx.dir("other");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        let second = fx.h.add(AddPath::Abs(other.clone())).unwrap();
        let put = |name: &str| {
            fx.img(&format!("lib/收集箱/{name}"), name.as_bytes());
            let item = enqueue(
                &fx,
                &grouped(
                    RecordKind::New,
                    &lib.join("收集箱").join(name),
                    "g",
                    now_ms(),
                ),
            );
            fx.h.collected(vec![item], LIVE);
            fx.h.flush(SEC2);
        };
        put("a.png");
        assert_eq!(fx.h.inbox_unread(), 1);
        fx.h.set_default(LibraryId(second.id));
        assert_eq!(fx.h.inbox_unread(), 0);
        assert_eq!(inbox_counts(&fx).last(), Some(&0));
        // 新默认库的收集箱以外（原来的收集箱）再到图：不计数。
        put("b.png");
        assert_eq!(fx.h.inbox_unread(), 0);

        // 改收集箱名字也清零。
        let first = fx.h.list().into_iter().find(|l| !l.is_default).unwrap();
        fx.h.set_default(LibraryId(first.id));
        put("c.png");
        assert_eq!(fx.h.inbox_unread(), 1);
        fx.h.set_inbox("收件".into()).unwrap();
        assert_eq!(fx.h.inbox_unread(), 0);
        assert_eq!(inbox_counts(&fx).last(), Some(&0));
    }

    #[test]
    fn inbox_path_created_on_demand() {
        let fx = Fx::new();
        assert_eq!(fx.h.inbox_path(), None, "没有默认库");
        let lib = fx.dir("lib");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        fs::remove_dir(lib.join("收集箱")).unwrap();
        assert_eq!(fx.h.inbox_path(), Some(lib.join("收集箱")));
        assert!(lib.join("收集箱").is_dir());
    }

    #[test]
    fn rescan_uses_started_ms_given_at_start() {
        let mut fx = Fx::new();
        // 启动时刻由调用方给（与收件监听同一个值），不是工作线程自己取的。
        fx.started_ms = now_ms() - 10_000;
        fx.restart();
        let lib = fx.dir("lib");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        let id = fx.img("lib/a.png", b"a");
        let r = grouped(RecordKind::New, &lib.join("a.png"), "g", now_ms() - 5_000);
        queue::write_record(&config(&fx), &r).unwrap();
        fx.h.poke();
        assert!(fx.h.get(id).unwrap().source.is_some());
        let e = fx.undo.take().expect("启动之后写下的记录算运行中新到的");
        assert_eq!(e.kind, OpKind::Collect);
    }

    #[test]
    fn external_check_rescans_queue() {
        let fx = Fx::new();
        let lib = fx.dir("lib");
        fx.h.add(AddPath::Abs(lib.clone())).unwrap();
        let id = fx.img("lib/a.png", b"a");
        let mut r = rec(
            RecordKind::New,
            &lib.join("a.png"),
            "https://e.com/p",
            &["x"],
            1,
        );
        r.group = "g".into();
        let q = queue::write_record(&config(&fx), &r).unwrap();
        fx.h.poke();
        assert_eq!(fx.tags_of(id), vec!["x"]);
        fx.h.flush(SEC2);
        assert!(!q.exists());
        // 启动前就有的记录（积压）：不记撤销。
        assert!(fx.undo.take().is_none());
    }
}
