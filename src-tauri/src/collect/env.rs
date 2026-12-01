//! 收件进程找应用配置目录：与 Tauri 的 `app_config_dir` 同规则。

use std::ffi::OsString;
use std::path::PathBuf;

const IDENTIFIER: &str = "app.glance.desktop";

/// 纯函数：调试构建里环境变量 `GLANCE_CONFIG_DIR` 优先。
pub fn config_dir_from(env: Option<OsString>) -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(v) = env.filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(v));
    }
    #[cfg(not(debug_assertions))]
    let _ = env;
    Some(dirs::config_dir()?.join(IDENTIFIER))
}

pub fn config_dir() -> Option<PathBuf> {
    config_dir_from(std::env::var_os("GLANCE_CONFIG_DIR"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_dir_suffix() {
        let d = config_dir_from(None).unwrap();
        assert_eq!(d.file_name().unwrap(), "app.glance.desktop");
    }

    #[cfg(debug_assertions)]
    #[test]
    fn config_dir_env_override() {
        let d = config_dir_from(Some("/tmp/x-cfg".into())).unwrap();
        assert_eq!(d, PathBuf::from("/tmp/x-cfg"));
        let d = config_dir_from(Some("".into())).unwrap();
        assert_eq!(d.file_name().unwrap(), "app.glance.desktop");
    }
}
