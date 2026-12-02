//! 智能文件夹（设计 10.9）：存在应用配置目录的 `smart_folders.json`（经 `state::store` 写盘），
//! 首次写入两个预置，之后只按用户的增删改走；计数由索引线程在记录或标注变化后算。
//!
//! 文件与线上字段一律 camelCase（`format`、`seeded`、`nextId`、`items`）。
//! 文件里只存跨启动稳定的东西：素材库范围存库的 `uid`（`{"kind": "lib", "libUid", "dir"}`），
//! 不存每次启动重新分配的 `LibraryId`；带相似条件（`FileId` 或探针号，都只在本次运行有效）与
//! “当前文件夹”范围的查询不能保存，读入时遇到这样的条目（或别的读不出的条目）只丢掉那一条。
//! 发给前端时（[`SavedFolder::to_wire`]）再按当次的清单把 `uid` 换回 `LibraryId`。

use super::query::{Preset, Scope, SearchQuery, TagsCond, TimeCond, TimeField};
use super::worker::ResolvedScope;
use crate::library::model::LibraryId;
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

/// 存盘的范围：素材库存稳定的 `uid`，不存 `LibraryId`。没有“当前文件夹”。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SavedScope {
    All,
    #[serde(rename_all = "camelCase")]
    Lib {
        lib_uid: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dir: Option<String>,
    },
}

/// 存盘与索引线程用的智能文件夹。文件里 `query.scope` 写的是 [`SavedScope`]；
/// 内存里范围以 `scope` 为准，`query.scope` 只是占位（恒为全部素材库），`query.similar` 恒为空。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RawFolder", into = "RawFolder")]
pub struct SavedFolder {
    pub id: u32,
    pub name: String,
    pub scope: SavedScope,
    pub query: SearchQuery,
}

/// 文件里一条的原样：`query` 先当 JSON 读，范围另行解析。
#[derive(Serialize, Deserialize)]
struct RawFolder {
    id: u32,
    name: String,
    query: serde_json::Value,
}

impl TryFrom<RawFolder> for SavedFolder {
    type Error = String;

    fn try_from(raw: RawFolder) -> Result<Self, String> {
        let mut q = raw.query;
        let obj = q.as_object_mut().ok_or("query")?;
        let scope = obj.insert("scope".into(), serde_json::json!({"kind": "all"}));
        let scope: SavedScope =
            serde_json::from_value(scope.ok_or("scope")?).map_err(|e| e.to_string())?;
        let query: SearchQuery = serde_json::from_value(q).map_err(|e| e.to_string())?;
        if query.similar.is_some() {
            return Err("similar".into());
        }
        Ok(SavedFolder {
            id: raw.id,
            name: raw.name,
            scope,
            query,
        })
    }
}

impl From<SavedFolder> for RawFolder {
    fn from(f: SavedFolder) -> RawFolder {
        let mut query = serde_json::to_value(&f.query).unwrap_or_default();
        if let Some(obj) = query.as_object_mut() {
            obj.insert(
                "scope".into(),
                serde_json::to_value(&f.scope).unwrap_or_default(),
            );
        }
        RawFolder {
            id: f.id,
            name: f.name,
            query,
        }
    }
}

/// 发给前端的智能文件夹：范围按当次的清单换回 `LibraryId`。库已不在清单里时 `missing` 为真，
/// 范围里的编号是不会分配的 0（打开时按不认识的库处理，计数为 0），不会指向别的库。
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartFolder {
    pub id: u32,
    pub name: String,
    pub query: SearchQuery,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub missing: bool,
}

impl SavedFolder {
    /// `ids` 是（库 `uid` → 当次的 `LibraryId.0`）。
    pub fn to_wire(&self, ids: &HashMap<String, u32>) -> SmartFolder {
        let (scope, missing) = match &self.scope {
            SavedScope::All => (Scope::All, false),
            SavedScope::Lib { lib_uid, dir } => {
                let id = ids.get(lib_uid).copied();
                (
                    Scope::Lib {
                        id: LibraryId(id.unwrap_or(0)),
                        dir: dir.clone(),
                    },
                    id.is_none(),
                )
            }
        };
        SmartFolder {
            id: self.id,
            name: self.name.clone(),
            query: SearchQuery {
                scope,
                ..self.query.clone()
            },
            missing,
        }
    }
}

/// 前端交来的查询换成存盘的样子：`libs` 是（库编号 → `uid`）。带相似条件或范围是“当前文件夹”的
/// `Err("notSavable")`；范围里的库不在清单里 `Err("notFound")`。
pub fn to_saved(
    query: SearchQuery,
    libs: &HashMap<u32, String>,
) -> Result<(SavedScope, SearchQuery), String> {
    if query.similar.is_some() {
        return Err("notSavable".into());
    }
    let scope = match &query.scope {
        Scope::All => SavedScope::All,
        Scope::Lib { id, dir } => SavedScope::Lib {
            lib_uid: libs.get(&id.0).ok_or("notFound")?.clone(),
            dir: dir.clone().filter(|d| !d.is_empty()),
        },
        Scope::Folder => return Err("notSavable".into()),
    };
    Ok((
        scope,
        SearchQuery {
            scope: Scope::All,
            ..query
        },
    ))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SmartFile {
    pub format: u32,
    pub seeded: bool,
    pub next_id: u32,
    #[serde(deserialize_with = "lenient_items")]
    pub items: Vec<SavedFolder>,
}

/// 逐条读：读不出的（含开发中留下的旧格式、带相似条件的）只丢掉那一条。
fn lenient_items<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<SavedFolder>, D::Error> {
    let raw = Vec::<serde_json::Value>::deserialize(d)?;
    Ok(raw
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect())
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
pub type Publish = Box<dyn Fn(&[SavedFolder]) + Send + Sync>;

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
            file.items.push(SavedFolder {
                id,
                name: name.to_string(),
                scope: SavedScope::All,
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

    pub fn list(&self) -> Vec<SavedFolder> {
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

    /// `scope` 与 `query` 来自 [`to_saved`]。
    pub fn add(
        &self,
        name: &str,
        scope: SavedScope,
        query: SearchQuery,
    ) -> Result<SavedFolder, String> {
        let name = valid_name(name)?;
        self.mutate(|f| {
            let item = SavedFolder {
                id: f.next_id,
                name,
                scope,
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
        edit: impl FnOnce(&mut SavedFolder),
    ) -> Result<(), String> {
        let item = f
            .items
            .iter_mut()
            .find(|i| i.id == id)
            .ok_or_else(|| "notFound".to_string())?;
        edit(item);
        Ok(())
    }

    pub fn update(&self, id: u32, scope: SavedScope, query: SearchQuery) -> Result<(), String> {
        self.mutate(|f| {
            Self::with_item(f, id, |i| {
                i.scope = scope;
                i.query = query;
            })
        })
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

/// 存盘的范围换成索引线程里的根：按 `uid` 认库，`uid` 已不在清单里时为空。
pub fn resolve_saved(
    scope: &SavedScope,
    lib_scope: impl Fn(Option<Vec<String>>) -> ResolvedScope,
) -> ResolvedScope {
    match scope {
        SavedScope::All => lib_scope(None),
        SavedScope::Lib { lib_uid, dir } => {
            let mut scope = lib_scope(Some(vec![lib_uid.clone()]));
            if let Some(d) = dir.as_deref().filter(|d| !d.is_empty()) {
                for r in &mut scope.roots {
                    r.1 = Some(d.to_string());
                }
            }
            scope
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::query::{Preset, TagsCond, TimeCond, TimeField};
    use std::sync::Arc;

    type Log = Arc<Mutex<Vec<Vec<SavedFolder>>>>;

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
        assert_eq!(items[0].scope, SavedScope::All);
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
        let a = s.add("  猫  ", SavedScope::All, q("cat")).unwrap();
        assert_eq!(a.name, "猫");
        s.delete(a.id).unwrap();
        let b = s.add("狗", SavedScope::All, q("dog")).unwrap();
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
        assert_eq!(s.add("", SavedScope::All, q("x")).unwrap_err(), "badName");
        assert_eq!(
            s.add("   ", SavedScope::All, q("x")).unwrap_err(),
            "badName"
        );
        assert_eq!(
            s.add(&"长".repeat(65), SavedScope::All, q("x"))
                .unwrap_err(),
            "badName"
        );
        assert!(s.add(&"长".repeat(64), SavedScope::All, q("x")).is_ok());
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
        s.update(id, SavedScope::All, q("new")).unwrap();
        let f = file(d.path());
        let it = f.items.iter().find(|i| i.id == id).unwrap();
        assert_eq!(
            (it.name.as_str(), it.query.text.as_str()),
            ("新名字", "new")
        );
        assert_eq!(s.rename(999, "x").unwrap_err(), "notFound");
        assert_eq!(
            s.update(999, SavedScope::All, q("x")).unwrap_err(),
            "notFound"
        );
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
        assert_eq!(
            s.add("y", SavedScope::All, q("y")).unwrap_err(),
            "writeFailed"
        );
        assert_eq!(
            std::fs::read_to_string(d.path().join("smart_folders.json")).unwrap(),
            body
        );
    }

    #[test]
    fn run_scoped_or_invalid_items_are_dropped_on_load() {
        let d = tempfile::tempdir().unwrap();
        // 开发中留下的旧条目：范围存的是进程内的库编号、带相似条件、范围是当前文件夹；都丢掉，不崩。
        let body = r#"{"format":1,"seeded":true,"nextId":5,"items":[
            {"id":1,"name":"old","query":{"text":"","scope":{"kind":"lib","id":2}}},
            {"id":2,"name":"sim","query":{"text":"","scope":{"kind":"all"},"similar":{"id":7,"label":"a.png"}}},
            {"id":3,"name":"folder","query":{"text":"","scope":{"kind":"folder"}}},
            {"id":4,"name":"ok","query":{"text":"cat","scope":{"kind":"lib","libUid":"U1","dir":"a"}}}
        ]}"#;
        std::fs::write(d.path().join("smart_folders.json"), body).unwrap();
        let (s, _) = open(d.path(), true);
        let items = s.list();
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0].name, "ok");
        // 不当坏文件留底。
        assert!(
            std::fs::read_dir(d.path())
                .unwrap()
                .all(|e| { !e.unwrap().file_name().to_string_lossy().contains(".bad-") })
        );
    }

    fn lib_q(id: u32, dir: Option<&str>) -> SearchQuery {
        let mut scope = serde_json::json!({"kind": "lib", "id": id});
        if let Some(d) = dir {
            scope["dir"] = d.into();
        }
        serde_json::from_value(serde_json::json!({"text": "cat", "scope": scope})).unwrap()
    }

    #[test]
    fn library_scope_is_saved_by_uid_and_mapped_back_to_the_current_id() {
        let d = tempfile::tempdir().unwrap();
        let (s, _) = open(d.path(), true);
        let ids: HashMap<u32, String> = [(3, "U3".to_string())].into();
        let (scope, query) = to_saved(lib_q(3, Some("a/b")), &ids).unwrap();
        assert_eq!(
            scope,
            SavedScope::Lib {
                lib_uid: "U3".into(),
                dir: Some("a/b".into())
            }
        );
        let f = s.add("猫", scope, query).unwrap();
        // 文件里存 uid，不存这次运行的库编号。
        let raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(d.path().join("smart_folders.json")).unwrap())
                .unwrap();
        let saved = raw["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["id"] == f.id)
            .unwrap();
        assert_eq!(
            saved["query"]["scope"],
            serde_json::json!({"kind": "lib", "libUid": "U3", "dir": "a/b"})
        );
        // 重启后库编号变了：按 uid 换成当次的编号。
        drop(s);
        let (s, _) = open(d.path(), true);
        let f = s.list().into_iter().find(|i| i.id == f.id).unwrap();
        let now: HashMap<String, u32> = [("U3".to_string(), 5)].into();
        let w = f.to_wire(&now);
        assert_eq!(
            w.query.scope,
            Scope::Lib {
                id: crate::library::model::LibraryId(5),
                dir: Some("a/b".into())
            }
        );
        assert!(!w.missing);
        assert_eq!(w.query.text, "cat");
        // uid 已不在清单里：标为失效，编号是不会分配的 0，不指向别的库。
        let w = f.to_wire(&HashMap::new());
        assert!(w.missing);
        assert_eq!(
            w.query.scope,
            Scope::Lib {
                id: crate::library::model::LibraryId(0),
                dir: Some("a/b".into())
            }
        );
        // 全部素材库：原样。
        assert_eq!(s.list()[0].to_wire(&now).query.scope, Scope::All);
    }

    #[test]
    fn similar_folder_and_unknown_library_queries_cannot_be_saved() {
        let ids: HashMap<u32, String> = [(3, "U3".to_string())].into();
        let sim: SearchQuery = serde_json::from_value(serde_json::json!({
            "text": "", "scope": {"kind": "all"}, "similar": {"id": 7, "label": "a.png"}
        }))
        .unwrap();
        assert_eq!(to_saved(sim, &ids).unwrap_err(), "notSavable");
        let probe: SearchQuery = serde_json::from_value(serde_json::json!({
            "text": "", "scope": {"kind": "all"}, "similar": {"probe": 2, "label": "x"}
        }))
        .unwrap();
        assert_eq!(to_saved(probe, &ids).unwrap_err(), "notSavable");
        let folder: SearchQuery =
            serde_json::from_value(serde_json::json!({"text": "", "scope": {"kind": "folder"}}))
                .unwrap();
        assert_eq!(to_saved(folder, &ids).unwrap_err(), "notSavable");
        assert_eq!(to_saved(lib_q(9, None), &ids).unwrap_err(), "notFound");
    }

    #[test]
    fn resolve_saved_goes_by_uid() {
        let ls = |u: Option<Vec<String>>| ResolvedScope {
            roots: match u {
                None => vec![(0, None, vec![]), (1, None, vec![])],
                Some(v) if v == ["U3"] => vec![(1, None, vec![])],
                Some(_) => vec![],
            },
            direct: false,
        };
        assert_eq!(resolve_saved(&SavedScope::All, ls).roots.len(), 2);
        let lib = SavedScope::Lib {
            lib_uid: "U3".into(),
            dir: Some("a".into()),
        };
        assert_eq!(
            resolve_saved(&lib, ls).roots,
            vec![(1, Some("a".to_string()), vec![])]
        );
        let gone = SavedScope::Lib {
            lib_uid: "U9".into(),
            dir: None,
        };
        assert!(resolve_saved(&gone, ls).roots.is_empty());
    }

    #[test]
    fn next_id_never_collides_with_stored_ids() {
        let d = tempfile::tempdir().unwrap();
        let body = r#"{"format":1,"seeded":true,"nextId":1,"items":[{"id":7,"name":"x","query":{"text":"","scope":{"kind":"all"}}}]}"#;
        std::fs::write(d.path().join("smart_folders.json"), body).unwrap();
        let (s, _) = open(d.path(), true);
        assert_eq!(s.add("y", SavedScope::All, q("y")).unwrap().id, 8);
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
        assert_eq!(s.add("猫", SavedScope::All, q("cat")).unwrap().name, "猫");
        assert_eq!(log.lock().unwrap().len(), 2);
    }

    #[test]
    fn spawn_seeds_in_the_background() {
        let d = tempfile::tempdir().unwrap();
        let s = SmartStore::spawn(d.path().to_path_buf(), false, Box::new(|_| {}));
        assert_eq!(s.list()[0].name, "Untagged");
    }
}
