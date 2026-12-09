//! 素材库清单：`<配置目录>/libraries.json`。

use crate::state::recents::{RECENT_THUMBS, is_cache_key};
use crate::state::store;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListEntry {
    pub path: String,
    pub uid: String,
    #[serde(default)]
    pub count: Option<u64>,
    /// 打开这个库时前几张图的缩略图缓存键（首页卡片用）。
    #[serde(default, deserialize_with = "clean_thumbs")]
    pub thumbs: Vec<String>,
}

fn clean_thumbs<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let mut v = Vec::<String>::deserialize(d)?;
    v.retain(|k| is_cache_key(k));
    v.truncate(RECENT_THUMBS);
    Ok(v)
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ListFile {
    pub libraries: Vec<ListEntry>,
    pub default: Option<String>,
    /// 空串表示“还没定”，由 worker 按界面语言补上。
    pub inbox: String,
    /// 首页收集箱行：上次打开收集箱时记下的张数与缩略图键。
    /// 只在 `uid` 仍是默认库、`name` 仍是收集箱名时有效，否则当作没有。
    pub inbox_card: Option<InboxCard>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxCard {
    pub uid: String,
    pub name: String,
    #[serde(default)]
    pub count: Option<u64>,
    #[serde(default, deserialize_with = "clean_thumbs")]
    pub thumbs: Vec<String>,
}

const FILE: &str = "libraries.json";

pub fn load(config_dir: &Path) -> ListFile {
    store::load(&config_dir.join(FILE))
}

/// 同 `load`，但文件在而读不出或解析不了时返回 `None`（不存在算空清单）。
pub fn load_checked(config_dir: &Path) -> Option<ListFile> {
    match std::fs::read(config_dir.join(FILE)) {
        Ok(bytes) => serde_json::from_slice(&bytes).ok(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(ListFile::default()),
        Err(_) => None,
    }
}

/// 把读不出的清单改名留底（`libraries.json.bad-<毫秒>`），免得被之后写出的清单盖掉。
pub fn retire_bad(config_dir: &Path) -> std::io::Result<()> {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let to = config_dir.join(format!("{FILE}.bad-{ms}"));
    if to.exists() {
        return Err(std::io::ErrorKind::AlreadyExists.into());
    }
    std::fs::rename(config_dir.join(FILE), to)
}

pub fn save(config_dir: &Path, f: &ListFile) -> std::io::Result<()> {
    store::save(&config_dir.join(FILE), f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_roundtrip_and_old_file_without_count() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(load(tmp.path()), ListFile::default());
        assert_eq!(ListFile::default().inbox, "");
        let f = ListFile {
            libraries: vec![ListEntry {
                path: "/a/lib x#".into(),
                uid: "u1".into(),
                count: Some(3),
                thumbs: vec!["0123456789abcdef0123456789abcdef".into()],
            }],
            default: Some("u1".into()),
            inbox: "_inbox".into(),
            inbox_card: None,
        };
        save(tmp.path(), &f).unwrap();
        assert_eq!(load(tmp.path()), f);
        std::fs::write(
            tmp.path().join(FILE),
            r#"{"libraries":[{"path":"/b","uid":"u2"}]}"#,
        )
        .unwrap();
        let g = load(tmp.path());
        assert_eq!(g.libraries[0].count, None);
        assert_eq!(g.default, None);
        assert_eq!(g.inbox, "");
    }

    #[test]
    fn old_list_without_thumbs_reads_empty() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join(FILE),
            r#"{"libraries":[{"path":"/b","uid":"u2"}]}"#,
        )
        .unwrap();
        assert!(load(tmp.path()).libraries[0].thumbs.is_empty());
    }

    #[test]
    fn invalid_thumb_keys_dropped() {
        let tmp = tempfile::tempdir().unwrap();
        let ok = "0123456789abcdef0123456789abcdef";
        let json = format!(
            r#"{{"libraries":[{{"path":"/b","uid":"u2","thumbs":["{ok}","BAD","../x","{ok}","{ok}","{ok}","{ok}"]}}]}}"#
        );
        std::fs::write(tmp.path().join(FILE), json).unwrap();
        let t = load(tmp.path()).libraries.remove(0).thumbs;
        assert_eq!(t.len(), RECENT_THUMBS);
        assert!(t.iter().all(|k| k == ok));
    }

    #[test]
    fn load_checked_tells_missing_from_unreadable() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(load_checked(tmp.path()), Some(ListFile::default()));
        std::fs::write(tmp.path().join(FILE), "{ 坏").unwrap();
        assert_eq!(load_checked(tmp.path()), None);
        retire_bad(tmp.path()).unwrap();
        assert!(!tmp.path().join(FILE).exists());
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 1);
    }
}
