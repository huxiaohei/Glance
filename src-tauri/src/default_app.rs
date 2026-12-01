//! 默认看图工具：查询 Glance 是不是系统里图片的默认打开方式，以及“设为默认”。
//!
//! - macOS：经 LaunchServices 直接查询与设置，按 `IMAGE_EXTS` 由系统换算出的类型标识逐个设置。
//! - Windows：系统不允许程序自己改默认应用（防篡改），只能打开“设置 → 默认应用”，由用户确认；
//!   安装器在 `RegisteredApplications` 里登记了 Glance，设置页能直接跳到 Glance 那一页。
//! - 其他平台：不支持。
//!
//! 判断“是不是默认”只看 JPEG 与 PNG 两种最常见的格式，两种都是 Glance 才算。
//! 打开的设置页地址写死在这里，前端传不进任何网址。

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DefaultAppStatus {
    /// 这个平台能不能查询与引导（不能时界面上不显示任何相关入口）
    pub supported: bool,
    pub is_default: bool,
}

/// “设为默认”的结果：macOS 直接设好了（`done`），Windows 打开了系统设置（`settings`），或失败。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SetOutcome {
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Done,
    #[cfg_attr(not(windows), allow(dead_code))]
    Settings,
    Failed,
}

/// Windows 设置里“默认应用”页的地址。Glance 登记在本机（所有用户安装）时用 `registeredAppMachine`，
/// 否则用 `registeredAppUser`；Windows 10 不认识这个参数时停在“默认应用”总页。
#[cfg_attr(not(windows), allow(dead_code))]
fn settings_uri(machine: bool) -> &'static str {
    if machine {
        "ms-settings:defaultapps?registeredAppMachine=Glance"
    } else {
        "ms-settings:defaultapps?registeredAppUser=Glance"
    }
}

/// 比较系统给出的默认程序路径与本程序的路径：不分大小写，`/` 与 `\` 视为相同，去掉 `\\?\` 前缀。
#[cfg_attr(not(windows), allow(dead_code))]
fn same_exe(a: &str, b: &str) -> bool {
    let norm = |s: &str| {
        let s = s.trim().trim_matches('"').replace('/', "\\").to_lowercase();
        s.strip_prefix("\\\\?\\").map(str::to_owned).unwrap_or(s)
    };
    !a.trim().is_empty() && norm(a) == norm(b)
}

#[cfg(target_os = "macos")]
mod imp {
    use super::{DefaultAppStatus, SetOutcome};
    use crate::catalog::scan::IMAGE_EXTS;
    use objc2_core_foundation::{CFRetained, CFString};
    use std::ptr::NonNull;

    const ROLES_ALL: u32 = 0xFFFF_FFFF;

    #[link(name = "CoreServices", kind = "framework")]
    unsafe extern "C" {
        fn LSCopyDefaultRoleHandlerForContentType(
            content_type: &CFString,
            role: u32,
        ) -> *mut CFString;
        fn LSSetDefaultRoleHandlerForContentType(
            content_type: &CFString,
            role: u32,
            bundle_id: &CFString,
        ) -> i32;
        fn UTTypeCreatePreferredIdentifierForTag(
            tag_class: &CFString,
            tag: &CFString,
            conforming_to: *const CFString,
        ) -> *mut CFString;
    }

    fn take(p: *mut CFString) -> Option<String> {
        // Copy / Create 规则：返回的字符串归调用方所有
        NonNull::new(p).map(|p| unsafe { CFRetained::from_raw(p) }.to_string())
    }

    fn handler(uti: &str) -> Option<String> {
        take(unsafe { LSCopyDefaultRoleHandlerForContentType(&CFString::from_str(uti), ROLES_ALL) })
    }

    /// 扩展名对应的系统类型标识；系统不认识（动态标识 `dyn.`）的不要。
    pub(super) fn uti_of(ext: &str) -> Option<String> {
        let class = CFString::from_str("public.filename-extension");
        let uti = take(unsafe {
            UTTypeCreatePreferredIdentifierForTag(
                &class,
                &CFString::from_str(ext),
                std::ptr::null(),
            )
        })?;
        (!uti.starts_with("dyn.")).then_some(uti)
    }

    pub(super) fn utis() -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for ext in IMAGE_EXTS {
            if let Some(u) = uti_of(ext)
                && !out.contains(&u)
            {
                out.push(u);
            }
        }
        out
    }

    pub fn status(bundle_id: &str) -> DefaultAppStatus {
        let is_default = ["public.jpeg", "public.png"]
            .iter()
            .all(|u| handler(u).is_some_and(|h| h.eq_ignore_ascii_case(bundle_id)));
        DefaultAppStatus {
            supported: true,
            is_default,
        }
    }

    pub fn set(bundle_id: &str) -> SetOutcome {
        let id = CFString::from_str(bundle_id);
        let mut ok = true;
        for u in utis() {
            let r = unsafe {
                LSSetDefaultRoleHandlerForContentType(&CFString::from_str(&u), ROLES_ALL, &id)
            };
            ok &= r == 0;
        }
        if ok && status(bundle_id).is_default {
            SetOutcome::Done
        } else {
            SetOutcome::Failed
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::{DefaultAppStatus, SetOutcome, same_exe, settings_uri};
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    use windows_sys::Win32::UI::Shell::{ASSOCF_NONE, ASSOCSTR_EXECUTABLE, AssocQueryStringW};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// 这个扩展名的默认程序（可执行文件路径），读不到为 None。
    fn default_exe(ext: &str) -> Option<String> {
        let ext = wide(ext);
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let hr = unsafe {
            AssocQueryStringW(
                ASSOCF_NONE,
                ASSOCSTR_EXECUTABLE,
                ext.as_ptr(),
                std::ptr::null(),
                buf.as_mut_ptr(),
                &mut len,
            )
        };
        if hr != 0 {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..end]))
    }

    /// Glance 是不是登记在本机（所有用户安装）。
    fn registered_for_machine() -> bool {
        let key = wide("Software\\RegisteredApplications");
        let value = wide("Glance");
        let mut size = 0u32;
        let r = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key.as_ptr(),
                value.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut size,
            )
        };
        r == 0
    }

    pub fn status(_bundle_id: &str) -> DefaultAppStatus {
        let me = std::env::current_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let is_default = !me.is_empty()
            && [".jpg", ".png"]
                .iter()
                .all(|e| default_exe(e).is_some_and(|d| same_exe(&d, &me)));
        DefaultAppStatus {
            supported: true,
            is_default,
        }
    }

    pub fn set(_bundle_id: &str) -> SetOutcome {
        let uri = settings_uri(registered_for_machine());
        let opened = tauri_plugin_opener::open_url(uri, None::<&str>)
            .or_else(|_| tauri_plugin_opener::open_url("ms-settings:defaultapps", None::<&str>));
        if opened.is_ok() {
            SetOutcome::Settings
        } else {
            SetOutcome::Failed
        }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod imp {
    use super::{DefaultAppStatus, SetOutcome};
    pub fn status(_bundle_id: &str) -> DefaultAppStatus {
        DefaultAppStatus {
            supported: false,
            is_default: false,
        }
    }
    pub fn set(_bundle_id: &str) -> SetOutcome {
        SetOutcome::Failed
    }
}

/// 查询 Glance 是不是默认看图工具。系统调用不上主线程。
#[tauri::command]
pub async fn default_app_status(app: tauri::AppHandle) -> DefaultAppStatus {
    let id = app.config().identifier.clone();
    tauri::async_runtime::spawn_blocking(move || imp::status(&id))
        .await
        .unwrap_or(DefaultAppStatus {
            supported: false,
            is_default: false,
        })
}

/// 设为默认看图工具：macOS 直接设置，Windows 打开系统设置的“默认应用”页。
#[tauri::command]
pub async fn default_app_set(app: tauri::AppHandle) -> SetOutcome {
    let id = app.config().identifier.clone();
    tauri::async_runtime::spawn_blocking(move || imp::set(&id))
        .await
        .unwrap_or(SetOutcome::Failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_uri_names_glance_and_install_scope() {
        assert_eq!(
            settings_uri(false),
            "ms-settings:defaultapps?registeredAppUser=Glance"
        );
        assert_eq!(
            settings_uri(true),
            "ms-settings:defaultapps?registeredAppMachine=Glance"
        );
    }

    #[test]
    fn same_exe_ignores_case_slashes_quotes_and_verbatim_prefix() {
        assert!(same_exe(
            r"C:\Users\a\AppData\Local\Glance\glance.exe",
            r"c:\users\a\appdata\local\glance\GLANCE.EXE"
        ));
        assert!(same_exe(
            r#""C:/Program Files/Glance/glance.exe""#,
            r"\\?\C:\Program Files\Glance\glance.exe"
        ));
        assert!(!same_exe(
            r"C:\Windows\System32\rundll32.exe",
            r"C:\Program Files\Glance\glance.exe"
        ));
        assert!(!same_exe("", ""));
    }

    #[test]
    fn outcome_and_status_serialize_in_camel_case() {
        assert_eq!(
            serde_json::to_value(SetOutcome::Settings).unwrap(),
            "settings"
        );
        assert_eq!(
            serde_json::to_value(DefaultAppStatus {
                supported: true,
                is_default: false
            })
            .unwrap(),
            serde_json::json!({ "supported": true, "isDefault": false })
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_maps_every_image_extension_to_a_system_type() {
        // 只读查询，不改系统设置
        assert_eq!(imp::uti_of("jpg").as_deref(), Some("public.jpeg"));
        assert_eq!(imp::uti_of("png").as_deref(), Some("public.png"));
        let utis = imp::utis();
        for u in [
            "public.jpeg",
            "public.png",
            "public.heic",
            "public.tiff",
            "com.compuserve.gif",
        ] {
            assert!(utis.iter().any(|x| x == u), "缺 {u}：{utis:?}");
        }
        let s = imp::status("app.glance.desktop.not-installed");
        assert!(s.supported && !s.is_default);
    }
}
