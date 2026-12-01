//! 素材库清单：`<配置目录>/libraries.json`。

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
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ListFile {
    pub libraries: Vec<ListEntry>,
    pub default: Option<String>,
    /// 空串表示“还没定”，由 worker 按界面语言补上。
    pub inbox: String,
}

const FILE: &str = "libraries.json";

pub fn load(config_dir: &Path) -> ListFile {
    store::load(&config_dir.join(FILE))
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
            }],
            default: Some("u1".into()),
            inbox: "_inbox".into(),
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
}
