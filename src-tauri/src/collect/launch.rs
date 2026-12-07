//! 把收来的图交给 Glance 打开：开着就转交给已开的实例（单实例插件或系统的打开请求），没开就启动。
//! 路径只由后端从令牌表取出，扩展与前端都传不进。

use std::path::Path;

/// 与 `tauri.conf.json` 和 `env.rs::IDENTIFIER` 一致。
#[cfg(any(target_os = "macos", test))]
const BUNDLE_ID: &str = "app.glance.desktop";

/// 以“打开这个文件”的方式交给 Glance。
#[allow(clippy::result_unit_err)]
pub fn open_in_glance(path: &Path) -> Result<(), ()> {
    #[cfg(debug_assertions)]
    if let Some(f) = std::env::var_os("GLANCE_REVEAL_DRYRUN").filter(|v| !v.is_empty()) {
        return std::fs::write(f, path.to_string_lossy().as_bytes()).map_err(|_| ());
    }
    platform(path)
}

#[cfg(target_os = "macos")]
fn platform(path: &Path) -> Result<(), ()> {
    // 收件进程的标准输入输出是浏览器的 Native Messaging 管道，不让 `open` 碰它们。
    let st = std::process::Command::new("/usr/bin/open")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .arg("-b")
        .arg(BUNDLE_ID)
        .arg(path)
        .status()
        .map_err(|_| ())?;
    if st.success() {
        Ok(())
    } else {
        Err(())
    }
}

#[cfg(windows)]
fn platform(path: &Path) -> Result<(), ()> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;

    // 收件进程由浏览器放进作业对象，浏览器关闭或进程结束时可能连带杀掉子进程，
    // 所以先脱离作业；作业不允许脱离时 spawn 以拒绝访问失败，退到 ShellExecute。
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    const SW_SHOWNORMAL: i32 = 1;

    let exe = std::env::current_exe().map_err(|_| ())?;
    // 标准句柄也不能继承：收件进程的 stdin / stdout 是浏览器的 Native Messaging 管道，
    // Glance 攥着它们会让浏览器收不到 EOF，也会把 Glance 的输出混进帧流。
    // ShellExecute 不传标准句柄，退路不受影响。
    match std::process::Command::new(&exe)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .arg(path)
        .creation_flags(CREATE_BREAKAWAY_FROM_JOB | DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
        .spawn()
    {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            let wide = |s: &std::ffi::OsStr| -> Vec<u16> {
                s.encode_wide().chain(std::iter::once(0)).collect()
            };
            let verb = wide(std::ffi::OsStr::new("open"));
            let file = wide(exe.as_os_str());
            let mut quoted = std::ffi::OsString::from("\"");
            quoted.push(path.as_os_str());
            quoted.push("\"");
            let params = wide(&quoted);
            // SAFETY: 三个参数都是以 0 结尾的宽字符串，调用期间一直有效。
            let r = unsafe {
                ShellExecuteW(
                    std::ptr::null_mut(),
                    verb.as_ptr(),
                    file.as_ptr(),
                    params.as_ptr(),
                    std::ptr::null(),
                    SW_SHOWNORMAL,
                )
            };
            // 返回值大于 32 表示成功。
            if r as usize > 32 {
                Ok(())
            } else {
                Err(())
            }
        }
        Err(_) => Err(()),
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
fn platform(_path: &Path) -> Result<(), ()> {
    Err(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundle_id_matches_config_dir_identifier() {
        let d = crate::collect::env::config_dir_from(None).unwrap();
        assert_eq!(d.file_name().unwrap(), BUNDLE_ID);
        let conf = include_str!("../../tauri.conf.json");
        assert!(conf.contains(&format!("\"identifier\": \"{BUNDLE_ID}\"")));
    }
}
