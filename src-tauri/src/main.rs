// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // 浏览器经本机通道启动时（参数里有 `chrome-extension://`）进入收件模式，不起界面。
    if let Some(code) = glance_lib::collect::host::detect_and_run() {
        std::process::exit(code)
    }
    glance_lib::run()
}
