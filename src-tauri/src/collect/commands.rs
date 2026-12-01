//! 收集箱的命令：未看过的新图数、看过了、打开收集箱。

use crate::library::Handle;
use tauri::{AppHandle, State};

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
