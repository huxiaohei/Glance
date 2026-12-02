//! 本机通道的登记：浏览器找 Glance 收件进程靠 Native Messaging 清单。
//! macOS 写 Chrome / Edge 的 `NativeMessagingHosts` 目录；Windows 写配置目录里的清单加 HKCU 两项
//! （安装器已在 `$INSTDIR` 写过一份，这里只在缺了或路径不对时补）。
//! 启动时在后台线程 `ensure`，设置里的“修复连接”是手动 `repair`。

use super::ids::allowed_origins;
use super::proto::PROTO_MIN;
use super::queue::read_heartbeat;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

/// 正式版与调试版主机名不同：免得 `tauri dev` 改掉正式版的登记。
#[cfg(not(debug_assertions))]
pub const HOST_NAME: &str = "app.glance.collector";
#[cfg(debug_assertions)]
pub const HOST_NAME: &str = "app.glance.collector.dev";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Browser {
    Chrome,
    Edge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RepairReason {
    /// 已装的浏览器缺清单。
    Missing,
    /// 清单里的路径（或扩展白名单）不对。
    WrongPath,
    /// Glance 在 dmg / 隔离路径里运行，现在写了也会失效。
    Transient,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CollectorStatus {
    Connected { last_seen_ms: i64, ext: String },
    NotInstalled,
    NeedsRepair { reason: RepairReason },
    Outdated,
    NoBrowser,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct StoreReady {
    pub chrome: bool,
    pub edge: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectorInfo {
    pub status: CollectorStatus,
    pub store_ready: StoreReady,
}

pub struct RegEnv {
    pub home: PathBuf,
    pub config_dir: PathBuf,
    pub exe: PathBuf,
}

/// 清单内容。`path` 是 Glance 可执行文件的绝对路径。
pub fn manifest_json(exe: &Path, origins: &[String]) -> String {
    let v = serde_json::json!({
        "name": HOST_NAME,
        "description": "Glance",
        "path": exe.to_string_lossy(),
        "type": "stdio",
        "allowed_origins": origins,
    });
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

/// 清单文本是否指向 `exe`（`check_origins` 为真时还要白名单一致，商店 ID 补上后旧清单会被重写；
/// 两个平台的检查都传真）。
fn manifest_matches(text: &str, exe: &Path, check_origins: bool) -> bool {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else {
        return false;
    };
    let Some(path) = v["path"].as_str() else {
        return false;
    };
    let same_path = if cfg!(windows) {
        path.eq_ignore_ascii_case(&exe.to_string_lossy())
    } else {
        path == exe.to_string_lossy()
    };
    if !same_path {
        return false;
    }
    if !check_origins {
        return true;
    }
    let want = allowed_origins();
    let got: Vec<&str> = v["allowed_origins"]
        .as_array()
        .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
        .unwrap_or_default();
    got.len() == want.len() && want.iter().all(|w| got.contains(&w.as_str()))
}

fn is_transient(exe: &Path) -> bool {
    let s = exe.to_string_lossy();
    s.starts_with("/Volumes/") || s.contains("AppTranslocation")
}

enum Inspect {
    // 只在 macOS 上构造：Windows 上永远不报 NoBrowser
    #[cfg_attr(windows, allow(dead_code))]
    NoBrowser,
    Ok,
    Bad(RepairReason),
}

pub fn status(env: &RegEnv) -> CollectorStatus {
    if is_transient(&env.exe) {
        return CollectorStatus::NeedsRepair {
            reason: RepairReason::Transient,
        };
    }
    match imp::inspect(env) {
        Inspect::NoBrowser => return CollectorStatus::NoBrowser,
        Inspect::Bad(reason) => return CollectorStatus::NeedsRepair { reason },
        Inspect::Ok => {}
    }
    match read_heartbeat(&env.config_dir) {
        None => CollectorStatus::NotInstalled,
        Some(hb) if hb.proto < PROTO_MIN => CollectorStatus::Outdated,
        Some(hb) => CollectorStatus::Connected {
            last_seen_ms: hb.last_seen_ms,
            ext: hb.ext,
        },
    }
}

/// 重写清单（与 Windows 上的注册表项）。Transient 时什么也不写。
pub fn repair(env: &RegEnv) -> io::Result<()> {
    if is_transient(&env.exe) {
        return Err(io::Error::other("transient path"));
    }
    imp::write_all(env, &manifest_json(&env.exe, &allowed_origins()))
}

/// 启动时调：缺了或路径不对就补；Transient 不写；失败静默。
pub fn ensure(env: &RegEnv) {
    if let CollectorStatus::NeedsRepair { reason } = status(env)
        && reason != RepairReason::Transient
    {
        let _ = repair(env);
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    /// 浏览器的数据目录（相对 `Library/Application Support`）。只为已存在的写。
    const BROWSERS: [&str; 2] = ["Google/Chrome", "Microsoft Edge"];

    fn dirs(env: &RegEnv) -> Vec<PathBuf> {
        let base = env.home.join("Library/Application Support");
        BROWSERS
            .iter()
            .map(|b| base.join(b))
            .filter(|p| p.is_dir())
            .map(|p| p.join("NativeMessagingHosts"))
            .collect()
    }

    pub(super) fn inspect(env: &RegEnv) -> Inspect {
        let dirs = dirs(env);
        if dirs.is_empty() {
            return Inspect::NoBrowser;
        }
        for dir in dirs {
            match std::fs::read_to_string(dir.join(format!("{HOST_NAME}.json"))) {
                Err(_) => return Inspect::Bad(RepairReason::Missing),
                Ok(text) if !manifest_matches(&text, &env.exe, true) => {
                    return Inspect::Bad(RepairReason::WrongPath);
                }
                Ok(_) => {}
            }
        }
        Inspect::Ok
    }

    pub(super) fn write_all(env: &RegEnv, json: &str) -> io::Result<()> {
        for dir in dirs(env) {
            write_atomic(&dir.join(format!("{HOST_NAME}.json")), json)?;
        }
        Ok(())
    }
}

/// 先写同目录临时文件再改名。
fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    use std::io::Write;
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no parent"))?;
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".{HOST_NAME}.{}.tmp", std::process::id()));
    let result = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(windows)]
mod imp {
    use super::*;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ,
        RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW, RegGetValueW, RegSetValueExW,
    };

    const KEYS: [&str; 2] = [
        "Software\\Google\\Chrome\\NativeMessagingHosts",
        "Software\\Microsoft\\Edge\\NativeMessagingHosts",
    ];

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn subkey(base: &str) -> String {
        format!("{base}\\{HOST_NAME}")
    }

    /// 读键的默认值（字符串）。
    fn read_default(root: HKEY, sub: &str) -> Option<String> {
        let sub = wide(sub);
        let mut size: u32 = 0;
        // SAFETY: 只传有效的以 0 结尾的宽字符串与本地变量指针。
        let rc = unsafe {
            RegGetValueW(
                root,
                sub.as_ptr(),
                std::ptr::null(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut size,
            )
        };
        if rc != ERROR_SUCCESS || size == 0 {
            return None;
        }
        let mut buf = vec![0u16; (size as usize).div_ceil(2)];
        let mut size = (buf.len() * 2) as u32;
        // SAFETY: `buf` 至少有 `size` 字节。
        let rc = unsafe {
            RegGetValueW(
                root,
                sub.as_ptr(),
                std::ptr::null(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if rc != ERROR_SUCCESS {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..len]))
    }

    /// 在 HKCU 下写键的默认值。
    fn write_default(sub: &str, value: &str) -> io::Result<()> {
        let sub = wide(sub);
        let data = wide(value);
        let mut key: HKEY = std::ptr::null_mut();
        // SAFETY: 指针都指向本函数里活着的数据；打开的键在返回前关闭。
        unsafe {
            let rc = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                sub.as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                std::ptr::null(),
                &mut key,
                std::ptr::null_mut(),
            );
            if rc != ERROR_SUCCESS {
                return Err(io::Error::from_raw_os_error(rc as i32));
            }
            let rc = RegSetValueExW(
                key,
                std::ptr::null(),
                0,
                REG_SZ,
                data.as_ptr().cast(),
                (data.len() * 2) as u32,
            );
            RegCloseKey(key);
            if rc != ERROR_SUCCESS {
                return Err(io::Error::from_raw_os_error(rc as i32));
            }
        }
        Ok(())
    }

    fn manifest_file(env: &RegEnv) -> PathBuf {
        env.config_dir.join(format!("{HOST_NAME}.json"))
    }

    pub(super) fn inspect(env: &RegEnv) -> Inspect {
        for base in KEYS {
            let sub = subkey(base);
            // 先看 HKCU，只有它没有这一项时才退到 HKLM：过期的 HKCU 项不能被 HKLM 盖住。
            let hkcu = read_default(HKEY_CURRENT_USER, &sub);
            let (found, file) = match hkcu {
                Some(f) => (true, Some(f)),
                None => {
                    let f = read_default(HKEY_LOCAL_MACHINE, &sub);
                    (f.is_some(), f)
                }
            };
            let ok = file.is_some_and(|f| {
                std::fs::read_to_string(f).is_ok_and(|t| manifest_matches(&t, &env.exe, true))
            });
            if !ok {
                return Inspect::Bad(if found {
                    RepairReason::WrongPath
                } else {
                    RepairReason::Missing
                });
            }
        }
        Inspect::Ok
    }

    pub(super) fn write_all(env: &RegEnv, json: &str) -> io::Result<()> {
        let file = manifest_file(env);
        write_atomic(&file, json)?;
        let value = file.to_string_lossy().into_owned();
        for base in KEYS {
            write_default(&subkey(base), &value)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(not(windows))]
    use crate::collect::queue::{Heartbeat, write_heartbeat};

    #[cfg(not(windows))]
    fn env(dir: &Path) -> RegEnv {
        RegEnv {
            home: dir.join("home"),
            config_dir: dir.join("cfg"),
            exe: PathBuf::from("/Applications/Glance.app/Contents/MacOS/Glance"),
        }
    }

    #[cfg(not(windows))]
    fn hb(proto: u32) -> Heartbeat {
        Heartbeat {
            last_seen_ms: 5,
            ext: "1.0".into(),
            proto,
            browser: "chrome".into(),
        }
    }

    #[cfg(not(windows))]
    fn support(env: &RegEnv) -> PathBuf {
        env.home.join("Library/Application Support")
    }

    #[test]
    fn manifest_shape() {
        let origins = vec!["chrome-extension://abc/".to_string()];
        let text = manifest_json(Path::new("/x/Glance"), &origins);
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["name"], HOST_NAME);
        assert_eq!(v["description"], "Glance");
        assert_eq!(v["path"], "/x/Glance");
        assert_eq!(v["type"], "stdio");
        assert_eq!(v["allowed_origins"][0], "chrome-extension://abc/");
        for o in allowed_origins() {
            assert!(o.starts_with("chrome-extension://") && o.ends_with('/'));
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn repair_writes_only_installed_browsers() {
        let d = tempfile::tempdir().unwrap();
        let e = env(d.path());
        std::fs::create_dir_all(support(&e).join("Google/Chrome")).unwrap();
        repair(&e).unwrap();
        let chrome = support(&e)
            .join("Google/Chrome/NativeMessagingHosts")
            .join(format!("{HOST_NAME}.json"));
        assert!(chrome.is_file());
        assert!(!support(&e).join("Microsoft Edge").exists());
    }

    #[cfg(not(windows))]
    #[test]
    fn status_flow() {
        let d = tempfile::tempdir().unwrap();
        let e = env(d.path());
        std::fs::create_dir_all(support(&e).join("Google/Chrome")).unwrap();
        assert_eq!(
            status(&e),
            CollectorStatus::NeedsRepair {
                reason: RepairReason::Missing
            }
        );
        repair(&e).unwrap();
        assert_eq!(status(&e), CollectorStatus::NotInstalled);
        write_heartbeat(&e.config_dir, &hb(1)).unwrap();
        assert_eq!(
            status(&e),
            CollectorStatus::Connected {
                last_seen_ms: 5,
                ext: "1.0".into()
            }
        );
        write_heartbeat(&e.config_dir, &hb(0)).unwrap();
        assert_eq!(status(&e), CollectorStatus::Outdated);
        let file = support(&e)
            .join("Google/Chrome/NativeMessagingHosts")
            .join(format!("{HOST_NAME}.json"));
        std::fs::write(
            &file,
            manifest_json(Path::new("/elsewhere/Glance"), &allowed_origins()),
        )
        .unwrap();
        assert_eq!(
            status(&e),
            CollectorStatus::NeedsRepair {
                reason: RepairReason::WrongPath
            }
        );
        ensure(&e);
        assert_eq!(status(&e), CollectorStatus::Outdated);
    }

    #[cfg(not(windows))]
    #[test]
    fn no_browser_status() {
        let d = tempfile::tempdir().unwrap();
        let e = env(d.path());
        assert_eq!(status(&e), CollectorStatus::NoBrowser);
        ensure(&e);
        assert!(!support(&e).exists());
    }

    #[cfg(not(windows))]
    #[test]
    fn transient_exe_not_written() {
        let d = tempfile::tempdir().unwrap();
        let mut e = env(d.path());
        e.exe = PathBuf::from("/Volumes/Glance/Glance.app/Contents/MacOS/Glance");
        std::fs::create_dir_all(support(&e).join("Google/Chrome")).unwrap();
        assert_eq!(
            status(&e),
            CollectorStatus::NeedsRepair {
                reason: RepairReason::Transient
            }
        );
        assert!(repair(&e).is_err());
        ensure(&e);
        assert!(
            !support(&e)
                .join("Google/Chrome/NativeMessagingHosts")
                .exists()
        );
        e.exe = PathBuf::from("/private/var/folders/x/AppTranslocation/y/d/Glance.app/Glance");
        assert!(is_transient(&e.exe));
    }

    #[test]
    fn status_json_shape() {
        let v = serde_json::to_value(CollectorInfo {
            status: CollectorStatus::Connected {
                last_seen_ms: 7,
                ext: "1".into(),
            },
            store_ready: StoreReady {
                chrome: false,
                edge: true,
            },
        })
        .unwrap();
        assert_eq!(v["status"]["state"], "connected");
        assert_eq!(v["status"]["lastSeenMs"], 7);
        assert_eq!(v["storeReady"]["edge"], true);
        let v = serde_json::to_value(CollectorStatus::NeedsRepair {
            reason: RepairReason::WrongPath,
        })
        .unwrap();
        assert_eq!(v["state"], "needsRepair");
        assert_eq!(v["reason"], "wrongPath");
    }
}
