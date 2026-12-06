//! 收集箱的命令：未看过的新图数、看过了、打开收集箱。

use super::register::{self, Browser, CollectorInfo, RegEnv, StoreReady};
use crate::library::Handle;
use tauri::{AppHandle, Manager, State};

/// 商店地址：上架后填，地址只写在这里，前端传不进。
pub const CHROME_STORE_URL: Option<&str> = Some(
    "https://chromewebstore.google.com/detail/glance-collector/lnpfjfbbplkklnapmhfcdjfkhmjpojhl",
);
pub const EDGE_STORE_URL: Option<&str> = None;

fn store_url(browser: Browser) -> Option<&'static str> {
    match browser {
        Browser::Chrome => CHROME_STORE_URL,
        Browser::Edge => EDGE_STORE_URL,
    }
}

pub fn store_ready() -> StoreReady {
    StoreReady {
        chrome: CHROME_STORE_URL.is_some(),
        edge: EDGE_STORE_URL.is_some(),
    }
}

/// 登记环境：Tauri 路径解不出来时返回 `None`。
pub fn reg_env(app: &AppHandle) -> Option<RegEnv> {
    Some(RegEnv {
        home: app.path().home_dir().ok()?,
        config_dir: app.path().app_config_dir().ok()?,
        exe: std::env::current_exe().ok()?,
    })
}

fn info(app: &AppHandle) -> CollectorInfo {
    let status = match reg_env(app) {
        Some(env) => register::status(&env),
        None => register::CollectorStatus::NoBrowser,
    };
    CollectorInfo {
        status,
        store_ready: store_ready(),
    }
}

/// 设置里“浏览器扩展”一组的连接状态。
#[tauri::command(async)]
pub fn collector_status(app: AppHandle) -> CollectorInfo {
    info(&app)
}

/// “修复连接”：重写清单（Windows 上还有注册表项），返回修复后的状态。
#[tauri::command(async)]
pub fn collector_repair(app: AppHandle) -> CollectorInfo {
    if let Some(env) = reg_env(&app) {
        let _ = register::repair(&env);
    }
    info(&app)
}

/// 打开浏览器的扩展商店页。没有地址（还没上架）时返回 `Err`。
#[allow(clippy::result_unit_err)]
#[tauri::command(async)]
pub fn collector_open_store(browser: Browser) -> Result<(), ()> {
    open_with(store_url(browser), |url| {
        tauri_plugin_opener::open_url(url, None::<&str>).is_ok()
    })
}

fn open_with(url: Option<&str>, open: impl FnOnce(&str) -> bool) -> Result<(), ()> {
    let url = url.ok_or(())?;
    if open(url) {
        Ok(())
    } else {
        Err(())
    }
}

/// 默认素材库收集箱里还没看过的新图数（侧栏蓝点）。
#[tauri::command(async)]
pub fn inbox_unread(library: State<'_, Handle>) -> u32 {
    library.inbox_unread()
}

/// 用户看过收集箱了（点了侧栏那一行）：计数清零。
#[tauri::command(async)]
pub fn inbox_seen(library: State<'_, Handle>) {
    library.inbox_seen();
}

/// 打开默认素材库的收集箱（没有就建）；没有默认库或建不出来时返回 `false`。
/// 路径只在后端，经系统打开请求的同一入口交给前端。
#[tauri::command(async)]
pub fn library_open_inbox(app: AppHandle, library: State<'_, Handle>) -> bool {
    match library.inbox_path() {
        Some(path) => {
            crate::shell::submit(&app, path);
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_store_unavailable() {
        for (b, url, ready) in [
            (Browser::Chrome, CHROME_STORE_URL, store_ready().chrome),
            (Browser::Edge, EDGE_STORE_URL, store_ready().edge),
        ] {
            assert_eq!(ready, url.is_some());
            assert_eq!(store_url(b), url);
            // 用假的打开函数：地址有值时也不会真去开浏览器。
            let r = open_with(store_url(b), |_| true);
            assert_eq!(r.is_err(), url.is_none());
        }
        assert!(open_with(None, |_| true).is_err());
        assert!(open_with(Some("https://x"), |_| true).is_ok());
        assert!(open_with(Some("https://x"), |_| false).is_err());
    }

    #[test]
    fn store_urls_match_ids() {
        use super::super::ids::{CHROME_STORE_ID, EDGE_STORE_ID};
        for (url, id) in [
            (CHROME_STORE_URL, CHROME_STORE_ID),
            (EDGE_STORE_URL, EDGE_STORE_ID),
        ] {
            if let Some(url) = url {
                assert!(url.starts_with("https://"));
                assert!(url.ends_with(id.expect("有地址就该有 ID")));
            }
        }
    }
}
