//! 智能文件夹（设计 10.9）：存在应用配置目录的 `smart_folders.json`（经 `state::store` 写盘），
//! 首次写入两个预置，之后只按用户的增删改走；计数由索引线程在记录或标注变化后算。
//!
//! 文件与线上字段一律 camelCase（`format`、`seeded`、`nextId`、`items`）。

use super::query::{Preset, Scope, SearchQuery, TagsCond, TimeCond, TimeField};
use super::worker::ResolvedScope;
use crate::state::store;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// 名字的字数上限（trim 之后）。
pub const MAX_NAME: usize = 64;
/// 记录或标注变化后多久对智能文件夹求值（从第一处改动算起，期间的并进同一次）。
pub const COUNT_DELAY: Duration = Duration::from_secs(2);
const FILE: &str = "smart_folders.json";
const FORMAT: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartFolder {
    pub id: u32,
    pub name: String,
    pub query: SearchQuery,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SmartFile {
    pub format: u32,
    pub seeded: bool,
    pub next_id: u32,
    pub items: Vec<SmartFolder>,
}

impl Default for SmartFile {
    fn default() -> Self {
        SmartFile {
            format: FORMAT,
            seeded: false,
            next_id: 1,
            items: Vec::new(),
        }
    }
}

/// 清单变了之后的通知（持锁时调用，要快、不阻塞）。
pub type Publish = Box<dyn Fn(&[SmartFolder]) + Send + Sync>;

struct Inner {
    file: SmartFile,
    path: PathBuf,
    /// 文件读不出又改不了名留底、或是更新版本写的：只读，不写盘。
    writable: bool,
}

/// `smart_folders.json` 的内存副本与唯一写入方。读盘在后台线程里做（`spawn`），
/// 读完之前来的读写都等它读完，不会看到空清单或没写预置的清单。
pub struct SmartStore {
    inner: Mutex<Option<Inner>>,
    ready: Condvar,
    publish: Publish,
}

fn base_query(scope: Scope) -> SearchQuery {
    SearchQuery {
        text: String::new(),
        scope,
        tags: None,
        colors: None,
        formats: None,
        size: None,
        orient: None,
        rating: None,
        time: None,
        more: None,
        similar: None,
    }
}

/// 两个预置：名字按界面语言。
fn presets(zh: bool) -> [(&'static str, SearchQuery); 2] {
    let untagged = SearchQuery {
        tags: Some(TagsCond::None { none: true }),
        ..base_query(Scope::All)
    };
    let recent = SearchQuery {
        time: Some(TimeCond::Preset {
            field: TimeField::Collected,
            preset: Preset::D7,
        }),
        ..base_query(Scope::All)
    };
    if zh {
        [("还没打标签", untagged), ("最近收集", recent)]
    } else {
        [("Untagged", untagged), ("Recently collected", recent)]
    }
}

fn valid_name(name: &str) -> Result<String, String> {
    let n = name.trim();
    let len = n.chars().count();
    if (1..=MAX_NAME).contains(&len) {
        Ok(n.to_string())
    } else {
        Err("badName".into())
    }
}

/// 把读不出的文件改名留底（`smart_folders.json.bad-<毫秒>`），免得被之后写出的清单盖掉。
fn retire_bad(path: &Path) -> std::io::Result<()> {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".bad-{ms}"));
    let to = path.with_file_name(name);
    if to.exists() {
        return Err(std::io::ErrorKind::AlreadyExists.into());
    }
    std::fs::rename(path, to)
}

/// 读文件、必要时留底与写入预置（会碰磁盘）。
fn read_inner(config_dir: &Path, zh: bool) -> Inner {
    let path = config_dir.join(FILE);
    let mut writable = true;
    let mut file = match std::fs::read(&path) {
        Ok(bytes) => match serde_json::from_slice::<SmartFile>(&bytes) {
            Ok(f) => f,
            Err(_) => {
                writable = retire_bad(&path).is_ok();
                SmartFile::default()
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => SmartFile::default(),
        Err(_) => {
            writable = false;
            SmartFile::default()
        }
    };
    if file.format > FORMAT {
        writable = false;
    }
    let max_id = file.items.iter().map(|i| i.id).max().unwrap_or(0);
    file.next_id = file.next_id.max(max_id.saturating_add(1)).max(1);
    if !file.seeded && writable {
        for (name, query) in presets(zh) {
            let id = file.next_id;
            file.next_id += 1;
            file.items.push(SmartFolder {
                id,
                name: name.to_string(),
                query,
            });
        }
        file.seeded = true;
        let _ = store::save(&path, &file);
    }
    Inner {
        file,
        path,
        writable,
    }
}

impl SmartStore {
    fn pending(publish: Publish) -> SmartStore {
        SmartStore {
            inner: Mutex::new(None),
            ready: Condvar::new(),
            publish,
        }
    }

    fn fill(&self, inner: Inner) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        (self.publish)(&inner.file.items);
        *g = Some(inner);
        self.ready.notify_all();
    }

    /// 同步读入（测试用）：读 `<config_dir>/smart_folders.json`；不存在按空；读不出的改名留底后按空；
    /// 首次（`seeded` 为假）写入两个预置。结束时通知一次清单。
    pub fn load(config_dir: &Path, zh: bool, publish: Publish) -> SmartStore {
        let s = Self::pending(publish);
        s.fill(read_inner(config_dir, zh));
        s
    }

    /// 在后台线程读入，马上返回；读完之前的读写会等。
    pub fn spawn(config_dir: PathBuf, zh: bool, publish: Publish) -> Arc<SmartStore> {
        let dir = config_dir.clone();
        Self::spawn_with(config_dir, publish, move || read_inner(&dir, zh))
    }

    fn spawn_with(
        config_dir: PathBuf,
        publish: Publish,
        read: impl FnOnce() -> Inner + Send + 'static,
    ) -> Arc<SmartStore> {
        let s = Arc::new(Self::pending(publish));
        let me = s.clone();
        let started = std::thread::Builder::new()
            .name("glance-smart-load".into())
            .spawn(move || {
                // 读盘 panic 也要放行等着的人：按只读的空清单。
                let inner = catch_unwind(AssertUnwindSafe(read)).unwrap_or_else(|_| Inner {
                    file: SmartFile::default(),
                    path: config_dir.join(FILE),
                    writable: false,
                });
                me.fill(inner);
            })
            .is_ok();
        if !started {
            s.fill(Inner {
                file: SmartFile::default(),
                path: PathBuf::new(),
                writable: false,
            });
        }
        s
    }

    /// 等读完后在清单上做一件事。
    fn with<T>(&self, f: impl FnOnce(&mut Inner, &Publish) -> T) -> T {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        while g.is_none() {
            g = self.ready.wait(g).unwrap_or_else(|e| e.into_inner());
        }
        f(g.as_mut().expect("已读入"), &self.publish)
    }

    pub fn list(&self) -> Vec<SmartFolder> {
        self.with(|g, _| g.file.items.clone())
    }

    /// 在副本上改、写盘成功才生效并通知；写不出时内存里也不变。
    fn mutate<T>(&self, f: impl FnOnce(&mut SmartFile) -> Result<T, String>) -> Result<T, String> {
        self.with(|g, publish| {
            if !g.writable {
                return Err("writeFailed".into());
            }
            let mut next = g.file.clone();
            let out = f(&mut next)?;
            store::save(&g.path, &next).map_err(|_| "writeFailed".to_string())?;
            g.file = next;
            publish(&g.file.items);
            Ok(out)
        })
    }

    pub fn add(&self, name: &str, query: SearchQuery) -> Result<SmartFolder, String> {
        let name = valid_name(name)?;
        self.mutate(|f| {
            let item = SmartFolder {
                id: f.next_id,
                name,
                query,
            };
            f.next_id += 1;
            f.items.push(item.clone());
            Ok(item)
        })
    }

    fn with_item(
        f: &mut SmartFile,
        id: u32,
        edit: impl FnOnce(&mut SmartFolder),
    ) -> Result<(), String> {
        let item = f
            .items
            .iter_mut()
            .find(|i| i.id == id)
            .ok_or_else(|| "notFound".to_string())?;
        edit(item);
        Ok(())
    }

    pub fn update(&self, id: u32, query: SearchQuery) -> Result<(), String> {
        self.mutate(|f| Self::with_item(f, id, |i| i.query = query))
    }

    pub fn rename(&self, id: u32, name: &str) -> Result<(), String> {
        let name = valid_name(name)?;
        self.mutate(|f| Self::with_item(f, id, |i| i.name = name))
    }

    pub fn delete(&self, id: u32) -> Result<(), String> {
        self.mutate(|f| {
            let n = f.items.len();
            f.items.retain(|i| i.id != id);
            if f.items.len() == n {
                return Err("notFound".into());
            }
            Ok(())
        })
    }
}

/// 把查询的范围换成索引线程里的根：`libs` 是（库编号 → `uid`）；范围里的库不在清单里、
/// 或范围是“当前文件夹”（智能文件夹里不该有）时为空。`lib_scope(None)` 取全部库。
pub fn resolve(
    scope: &Scope,
    libs: &HashMap<u32, String>,
    lib_scope: impl Fn(Option<Vec<String>>) -> ResolvedScope,
) -> ResolvedScope {
    match scope {
        Scope::All => lib_scope(None),
        Scope::Lib { id, dir } => {
            let Some(uid) = libs.get(&id.0) else {
                return ResolvedScope::default();
            };
            let mut scope = lib_scope(Some(vec![uid.clone()]));
            if let Some(d) = dir.as_deref().filter(|d| !d.is_empty()) {
                for r in &mut scope.roots {
                    r.1 = Some(d.to_string());
                }
            }
            scope
        }
        Scope::Folder => ResolvedScope::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::query::{Preset, TagsCond, TimeCond, TimeField};
    use std::sync::Arc;

    type Log = Arc<Mutex<Vec<Vec<SmartFolder>>>>;

    fn open(dir: &Path, zh: bool) -> (SmartStore, Log) {
        let log: Log = Arc::default();
        let l = log.clone();
        let s = SmartStore::load(
            dir,
            zh,
            Box::new(move |items| l.lock().unwrap().push(items.to_vec())),
        );
        (s, log)
    }

    fn q(text: &str) -> SearchQuery {
        serde_json::from_value(serde_json::json!({"text": text, "scope": {"kind": "all"}})).unwrap()
    }

    fn file(dir: &Path) -> SmartFile {
        serde_json::from_slice(&std::fs::read(dir.join("smart_folders.json")).unwrap()).unwrap()
    }

    #[test]
    fn first_load_seeds_two_presets_in_the_ui_language() {
        let d = tempfile::tempdir().unwrap();
        let (s, log) = open(d.path(), true);
        let items = s.list();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].name, "还没打标签");
        assert_eq!(items[1].name, "最近收集");
        assert_eq!(items[0].query.scope, Scope::All);
        assert_eq!(items[0].query.tags, Some(TagsCond::None { none: true }));
        assert_eq!(
            items[1].query.time,
            Some(TimeCond::Preset {
                field: TimeField::Collected,
                preset: Preset::D7
            })
        );
        assert!(file(d.path()).seeded);
        assert_eq!(log.lock().unwrap().last().unwrap(), &items);
        let d2 = tempfile::tempdir().unwrap();
        let (e, _) = open(d2.path(), false);
        let names: Vec<_> = e.list().into_iter().map(|f| f.name).collect();
        assert_eq!(names, ["Untagged", "Recently collected"]);
    }

    #[test]
    fn deleted_preset_is_not_seeded_again_after_restart() {
        let d = tempfile::tempdir().unwrap();
        let (s, _) = open(d.path(), true);
        let first = s.list()[0].id;
        s.delete(first).unwrap();
        drop(s);
        let (s, _) = open(d.path(), true);
        let items = s.list();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].name, "最近收集");
    }

    #[test]
    fn save_lands_in_the_file_with_a_fresh_id() {
        let d = tempfile::tempdir().unwrap();
        let (s, log) = open(d.path(), true);
        let a = s.add("  猫  ", q("cat")).unwrap();
        assert_eq!(a.name, "猫");
        s.delete(a.id).unwrap();
        let b = s.add("狗", q("dog")).unwrap();
        assert_ne!(a.id, b.id, "id 不复用");
        let f = file(d.path());
        assert_eq!(f.items.last().unwrap(), &b);
        assert_eq!(f.format, 1);
        let raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(d.path().join("smart_folders.json")).unwrap())
                .unwrap();
        assert!(raw.get("nextId").is_some());
        assert_eq!(log.lock().unwrap().len(), 4);
    }

    #[test]
    fn bad_names_are_refused_and_change_nothing() {
        let d = tempfile::tempdir().unwrap();
        let (s, log) = open(d.path(), true);
        let before = s.list();
        assert_eq!(s.add("", q("x")).unwrap_err(), "badName");
        assert_eq!(s.add("   ", q("x")).unwrap_err(), "badName");
        assert_eq!(s.add(&"长".repeat(65), q("x")).unwrap_err(), "badName");
        assert!(s.add(&"长".repeat(64), q("x")).is_ok());
        assert_eq!(s.rename(before[0].id, " ").unwrap_err(), "badName");
        assert_eq!(s.list().len(), before.len() + 1);
        assert_eq!(s.list()[0].name, before[0].name);
        assert_eq!(log.lock().unwrap().len(), 2);
    }

    #[test]
    fn rename_update_delete_and_unknown_ids() {
        let d = tempfile::tempdir().unwrap();
        let (s, _) = open(d.path(), true);
        let id = s.list()[0].id;
        s.rename(id, "新名字").unwrap();
        s.update(id, q("new")).unwrap();
        let f = file(d.path());
        let it = f.items.iter().find(|i| i.id == id).unwrap();
        assert_eq!(
            (it.name.as_str(), it.query.text.as_str()),
            ("新名字", "new")
        );
        assert_eq!(s.rename(999, "x").unwrap_err(), "notFound");
        assert_eq!(s.update(999, q("x")).unwrap_err(), "notFound");
        assert_eq!(s.delete(999).unwrap_err(), "notFound");
        s.delete(id).unwrap();
        assert!(file(d.path()).items.iter().all(|i| i.id != id));
    }

    #[test]
    fn corrupt_file_is_moved_aside_not_overwritten() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("smart_folders.json"), b"{ not json").unwrap();
        let (s, _) = open(d.path(), true);
        assert_eq!(s.list().len(), 2);
        let aside: Vec<_> = std::fs::read_dir(d.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("smart_folders.json.bad-"))
            .collect();
        assert_eq!(aside.len(), 1);
        assert_eq!(
            std::fs::read(d.path().join(&aside[0])).unwrap(),
            b"{ not json"
        );
    }

    #[test]
    fn newer_format_is_read_only() {
        let d = tempfile::tempdir().unwrap();
        let body = r#"{"format":2,"seeded":true,"nextId":2,"items":[{"id":1,"name":"x","query":{"text":"","scope":{"kind":"all"}}}]}"#;
        std::fs::write(d.path().join("smart_folders.json"), body).unwrap();
        let (s, _) = open(d.path(), true);
        assert_eq!(s.list().len(), 1);
        assert_eq!(s.add("y", q("y")).unwrap_err(), "writeFailed");
        assert_eq!(
            std::fs::read_to_string(d.path().join("smart_folders.json")).unwrap(),
            body
        );
    }

    #[test]
    fn next_id_never_collides_with_stored_ids() {
        let d = tempfile::tempdir().unwrap();
        let body = r#"{"format":1,"seeded":true,"nextId":1,"items":[{"id":7,"name":"x","query":{"text":"","scope":{"kind":"all"}}}]}"#;
        std::fs::write(d.path().join("smart_folders.json"), body).unwrap();
        let (s, _) = open(d.path(), true);
        assert_eq!(s.add("y", q("y")).unwrap().id, 8);
    }

    #[test]
    fn resolve_maps_library_ids_and_dirs() {
        let libs: HashMap<u32, String> = [(3, "U3".to_string())].into();
        let ls = |u: Option<Vec<String>>| ResolvedScope {
            roots: match u {
                None => vec![(0, None, vec![]), (1, None, vec![])],
                Some(v) => v.iter().map(|_| (1, None, vec![])).collect(),
            },
            direct: false,
        };
        let all = resolve(&Scope::All, &libs, ls);
        assert_eq!(all.roots.len(), 2);
        let lib = Scope::Lib {
            id: crate::library::model::LibraryId(3),
            dir: Some("a/b".into()),
        };
        let r = resolve(&lib, &libs, ls);
        assert_eq!(r.roots, vec![(1, Some("a/b".to_string()), vec![])]);
        let gone = Scope::Lib {
            id: crate::library::model::LibraryId(9),
            dir: None,
        };
        assert!(resolve(&gone, &libs, ls).roots.is_empty());
        assert!(resolve(&Scope::Folder, &libs, ls).roots.is_empty());
    }

    #[test]
    fn reads_wait_for_the_background_load() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().to_path_buf();
        let log: Log = Arc::default();
        let l = log.clone();
        let s = SmartStore::spawn_with(
            dir.clone(),
            Box::new(move |items| l.lock().unwrap().push(items.to_vec())),
            move || {
                std::thread::sleep(Duration::from_millis(200));
                read_inner(&dir, true)
            },
        );
        // 读盘还没完：list 等着，拿到的是写好预置的清单，不是空的。
        assert_eq!(s.list().len(), 2);
        assert!(file(d.path()).seeded);
        assert_eq!(s.add("猫", q("cat")).unwrap().name, "猫");
        assert_eq!(log.lock().unwrap().len(), 2);
    }

    #[test]
    fn spawn_seeds_in_the_background() {
        let d = tempfile::tempdir().unwrap();
        let s = SmartStore::spawn(d.path().to_path_buf(), false, Box::new(|_| {}));
        assert_eq!(s.list()[0].name, "Untagged");
    }
}
