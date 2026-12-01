//! 运行中的 Glance 消费收件进程写下的待登记记录（设计 8 节）：启动时扫一遍 `collect-queue/`，
//! 之后监听它（去抖 200 ms），每次变化整个目录重读，按文件名排好序交给素材库工作线程。
//! 读目录在自己的线程里做，不占主线程；处理与删除记录都在工作线程里。

use crate::collect::queue::{self, QUEUE_DIR};
use crate::library::Handle;
use notify_debouncer_full::notify::RecursiveMode;
use notify_debouncer_full::{DebounceEventResult, new_debouncer};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

/// 监听的守卫：丢掉它时监听线程随之退出。
pub struct Consumer {
    stop: Arc<AtomicBool>,
    /// 只有测试读它。
    #[cfg_attr(not(test), allow(dead_code))]
    watching: Arc<AtomicBool>,
}

impl Consumer {
    /// 监听已经起好（之后新到的记录随事件送达）。测试用。
    #[cfg(test)]
    fn watching(&self) -> bool {
        self.watching.load(Ordering::Relaxed)
    }
}

impl Drop for Consumer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// 建 `collect-queue/`、起监听线程；目录建不出来或线程起不来时返回 `None`
/// （素材库工作线程的定时检查仍会重扫队列）。
pub fn start(config_dir: PathBuf, handle: Handle, started_ms: i64) -> Option<Consumer> {
    let dir = config_dir.join(QUEUE_DIR);
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("collect: 建不出待登记记录目录: {e}");
        return None;
    }
    let stop = Arc::new(AtomicBool::new(false));
    let watching = Arc::new(AtomicBool::new(false));
    let flags = (stop.clone(), watching.clone());
    std::thread::Builder::new()
        .name("glance-collect-queue".into())
        .spawn(move || run(config_dir, dir, handle, started_ms, flags))
        .ok()?;
    Some(Consumer { stop, watching })
}

/// 去抖时长（设计 8 节）。
const DEBOUNCE: Duration = Duration::from_millis(200);
/// 多久看一眼是否该退出。
const POLL: Duration = Duration::from_millis(250);

fn deliver(config_dir: &Path, handle: &Handle, started_ms: i64) {
    handle.collected(queue::read_all(config_dir), started_ms);
}

fn run(
    config_dir: PathBuf,
    dir: PathBuf,
    handle: Handle,
    started_ms: i64,
    (stop, watching): (Arc<AtomicBool>, Arc<AtomicBool>),
) {
    // 先扫一遍：监听可能起得很慢（FSEvents 在繁忙时要好几秒），积压不等它。
    deliver(&config_dir, &handle, started_ms);
    let (tx, rx) = mpsc::channel::<()>();
    let watcher = new_debouncer(DEBOUNCE, None, move |_res: DebounceEventResult| {
        // 出错也重扫一遍：整个目录重读，不依赖事件内容。
        let _ = tx.send(());
    })
    .and_then(|mut d| d.watch(&dir, RecursiveMode::NonRecursive).map(|()| d));
    let _watcher = match watcher {
        Ok(d) => {
            watching.store(true, Ordering::Relaxed);
            Some(d)
        }
        Err(e) => {
            // 监听起不来：只做启动时这一遍，之后由工作线程的定时检查（60 秒）兜底。
            eprintln!("collect: 监听待登记记录目录失败: {e}");
            None
        }
    };
    // 监听起好之后再扫一遍：补上两次之间新到的记录（重复送达由工作线程去重）。
    deliver(&config_dir, &handle, started_ms);
    while !stop.load(Ordering::Relaxed) {
        match rx.recv_timeout(POLL) {
            Ok(()) => {
                // 合并已经排着的通知，只读一遍目录。
                while rx.try_recv().is_ok() {}
                deliver(&config_dir, &handle, started_ms);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collect::queue::{QueueRecord, RecordKind};
    use crate::library::model::Source;
    use std::time::{Duration, Instant};

    fn rec(ms: i64) -> QueueRecord {
        QueueRecord {
            v: 1,
            kind: RecordKind::New,
            path: PathBuf::from("/nowhere/a.png"),
            lib: String::new(),
            group: "g".into(),
            source: Source {
                page: String::new(),
                title: String::new(),
                image: String::new(),
                collected_ms: ms,
            },
            tags: Vec::new(),
            ms,
        }
    }

    /// 至多等 `secs` 秒，直到收到的记录满足 `done`。
    fn wait_for(
        h: &Handle,
        secs: u64,
        done: impl Fn(&[(PathBuf, bool)]) -> bool,
    ) -> Vec<(PathBuf, bool)> {
        let until = Instant::now() + Duration::from_secs(secs);
        loop {
            let got = h.recorded_collected();
            if done(&got) || Instant::now() >= until {
                return got;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn consume_picks_up_new_file() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = std::fs::canonicalize(tmp.path()).unwrap();
        let started = 1_000_000;
        let old = queue::write_record(&cfg, &rec(started - 1)).unwrap();
        let (h, _) = Handle::recording();
        let c = start(cfg.clone(), h.clone(), started).expect("监听起得来");
        let got = wait_for(&h, 2, |g| !g.is_empty());
        assert!(
            got.contains(&(old.clone(), false)),
            "启动前已在的记录以积压送达：{got:?}"
        );
        assert!(got.iter().all(|(q, live)| *q != old || !*live));
        // 监听起得慢（整套测试并行时 FSEvents 要好几秒）：等它起好再计时。
        let until = Instant::now() + Duration::from_secs(20);
        while !c.watching() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(c.watching());

        let new = queue::write_record(&cfg, &rec(started + 5)).unwrap();
        let got = wait_for(&h, 5, |g| g.iter().any(|(q, _)| *q == new));
        assert!(
            got.iter().any(|(q, live)| *q == new && *live),
            "5 秒内收到新记录且算运行中新到的：{got:?}"
        );
    }

    #[test]
    fn start_creates_queue_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let cfg = tmp.path().join("config");
        let (h, _) = Handle::recording();
        let c = start(cfg.clone(), h, 0);
        assert!(c.is_some());
        assert!(cfg.join(QUEUE_DIR).is_dir());
    }
}
