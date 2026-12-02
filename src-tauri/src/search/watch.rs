//! 素材库的目录监听：每个在线库一个递归去抖监听器（去抖与目录会话相同）。
//!
//! 监听器在自己的线程里启动并由那条线程持有（向系统注册监听可能要等零点几秒到几秒，
//! 不能占索引线程）；回调只把结果交给调用方给的闭包，由闭包投成索引线程的消息。
//! [`LibWatch`] 被丢弃时停止监听。

use crate::catalog::reconcile::FsHint;
use crate::catalog::watch::{DEBOUNCE, hints_from};
use notify_debouncer_full::notify::RecursiveMode;
use notify_debouncer_full::{DebounceEventResult, new_debouncer};
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};

/// 监听的启动方式：测试可以不起（`Off`）或让它必然失败（`Failing`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchMode {
    Real,
    Off,
    Failing,
}

/// 监听器的回调：启动结果、去抖后的提示、运行中的报错。都在监听线程或回调线程里调用。
pub struct Sinks {
    pub started: Box<dyn FnOnce(bool) + Send>,
    pub hints: Box<dyn Fn(Vec<FsHint>) + Send + Sync>,
    pub lost: Box<dyn Fn() + Send + Sync>,
}

/// 丢弃即停止监听（监听线程放掉监听器并退出，不等它）。
pub struct LibWatch {
    _stop: Sender<()>,
}

/// 在新线程里给 `root` 启动递归监听；结果经 `sinks.started` 回报。线程起不来时按启动失败回报。
pub fn spawn(root: PathBuf, mode: WatchMode, sinks: Sinks) -> Option<LibWatch> {
    if mode == WatchMode::Off {
        return None;
    }
    let (stop_tx, stop_rx) = mpsc::channel::<()>();
    let Sinks {
        started,
        hints,
        lost,
    } = sinks;
    let started = std::sync::Arc::new(std::sync::Mutex::new(Some(started)));
    let started_in = started.clone();
    let report = move |ok: bool| {
        let f = started_in.lock().unwrap_or_else(|p| p.into_inner()).take();
        if let Some(f) = f {
            f(ok);
        }
    };
    let report_fail = report.clone();
    let spawned = std::thread::Builder::new()
        .name("glance-index-watch".into())
        .spawn(move || {
            if mode == WatchMode::Failing {
                report(false);
                return;
            }
            let hint_root = root.clone();
            let debouncer =
                new_debouncer(
                    DEBOUNCE,
                    None,
                    move |result: DebounceEventResult| match result {
                        Ok(events) => {
                            let h = hints_from(&hint_root, &events);
                            if !h.is_empty() {
                                hints(h);
                            }
                        }
                        Err(_) => lost(),
                    },
                )
                .and_then(|mut d| d.watch(&root, RecursiveMode::Recursive).map(|()| d));
            match debouncer {
                Ok(d) => {
                    report(true);
                    // 等到停止信号（发送端被丢弃）再放掉监听器
                    let _ = stop_rx.recv();
                    drop(d);
                }
                Err(_) => report(false),
            }
        });
    if spawned.is_err() {
        report_fail(false);
        return None;
    }
    Some(LibWatch { _stop: stop_tx })
}
