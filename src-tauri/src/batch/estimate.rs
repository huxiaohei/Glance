//! 批量模式的大小预估：按当前参数把处理清单里的图逐张完整编码一遍，只回报输出大小，不写盘。
//! 同一时刻只有最新的一轮有效：新一轮开始或取消时代号加一，旧线程在下一张之前停下，迟到的结果不发。

use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use glance_imaging::EditParams;
use serde::Serialize;
use tauri::State;
use tauri::ipc::Channel;

use crate::catalog::registry::{FileId, Registry};
use crate::decode::{Decoder, Gate};
use crate::edit::render::render_path;
use crate::search::build::yield_to_display;

/// 一张图的预估：`bytes` 为输出大小，读不出或编码失败时为 `None`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EstimateEvent {
    pub id: u32,
    pub bytes: Option<u64>,
}

#[derive(Default)]
pub struct EstimateState {
    generation: Arc<AtomicU64>,
}

impl EstimateState {
    /// 开始新一轮（作废上一轮）。参数不是压缩 / 转格式时只作废、不开始，返回假。
    /// `items` 按要算的先后排；路径为 `None`（已不在登记表里）的直接报失败。
    pub fn start(
        &self,
        items: Vec<(u32, Option<PathBuf>)>,
        params: EditParams,
        gate: &'static Gate,
        sink: impl Fn(EstimateEvent) + Send + 'static,
    ) -> bool {
        let mine = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        if !matches!(
            params,
            EditParams::Compress { .. } | EditParams::Convert { .. }
        ) {
            return false;
        }
        let generation = Arc::clone(&self.generation);
        std::thread::Builder::new()
            .name("glance-estimate".into())
            .spawn(move || {
                let live = || generation.load(Ordering::Acquire) == mine;
                for (id, path) in items {
                    if !live() {
                        return;
                    }
                    yield_to_display(gate);
                    let bytes = path.and_then(|p| {
                        std::panic::catch_unwind(AssertUnwindSafe(|| render_path(&p, &params)))
                            .ok()
                            .and_then(Result::ok)
                            .map(|(enc, _, _)| enc.bytes.len() as u64)
                    });
                    if !live() {
                        return;
                    }
                    sink(EstimateEvent { id, bytes });
                }
            })
            .is_ok()
    }

    /// 作废当前一轮：正在算的那张算完后不发，其余不再开始。
    pub fn cancel(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }
}

/// 开始预估：结果逐张经 `on_event` 推送。上一轮自动作废。
#[tauri::command(async)]
pub fn batch_estimate(
    ids: Vec<u32>,
    params: EditParams,
    on_event: Channel<EstimateEvent>,
    registry: State<'_, Arc<Registry>>,
    estimate: State<'_, EstimateState>,
) {
    let items = ids
        .into_iter()
        .map(|id| (id, registry.path(FileId(id))))
        .collect();
    estimate.start(items, params, Decoder::SYSTEM.gate, move |e| {
        // 前端已离开（窗口重载等）时发送失败，不是错误。
        let _ = on_event.send(e);
    });
}

/// 停止预估（退出批量模式、换参数前）。
#[tauri::command(async)]
pub fn batch_estimate_cancel(estimate: State<'_, EstimateState>) {
    estimate.cancel();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::details::testimg::jpeg;
    use glance_imaging::PngMode;
    use std::sync::mpsc;
    use std::time::Duration;

    static GATE: Gate = Gate::new(2);

    fn compress() -> EditParams {
        EditParams::Compress {
            quality: 50,
            max_edge: None,
            png_mode: PngMode::Lossless,
        }
    }

    fn collect(rx: &mpsc::Receiver<EstimateEvent>) -> Vec<EstimateEvent> {
        let mut out = Vec::new();
        while let Ok(e) = rx.recv_timeout(Duration::from_secs(10)) {
            out.push(e);
        }
        out
    }

    #[test]
    fn reports_output_size_per_image_in_order() {
        let t = tempfile::tempdir().unwrap();
        let a = t.path().join("a.jpg");
        let b = t.path().join("b.jpg");
        std::fs::write(&a, jpeg(64, 48)).unwrap();
        std::fs::write(&b, jpeg(32, 32)).unwrap();
        let want_a = render_path(&a, &compress()).unwrap().0.bytes.len() as u64;
        let want_b = render_path(&b, &compress()).unwrap().0.bytes.len() as u64;
        let (tx, rx) = mpsc::channel();
        let st = EstimateState::default();
        assert!(st.start(
            vec![(2, Some(b)), (1, Some(a)), (9, None)],
            compress(),
            &GATE,
            move |e| tx.send(e).unwrap(),
        ));
        assert_eq!(
            collect(&rx),
            vec![
                EstimateEvent {
                    id: 2,
                    bytes: Some(want_b)
                },
                EstimateEvent {
                    id: 1,
                    bytes: Some(want_a)
                },
                EstimateEvent { id: 9, bytes: None },
            ]
        );
    }

    #[test]
    fn unreadable_file_reports_none() {
        let t = tempfile::tempdir().unwrap();
        let bad = t.path().join("bad.jpg");
        std::fs::write(&bad, b"not an image").unwrap();
        let (tx, rx) = mpsc::channel();
        let st = EstimateState::default();
        st.start(vec![(1, Some(bad))], compress(), &GATE, move |e| {
            tx.send(e).unwrap()
        });
        assert_eq!(collect(&rx), vec![EstimateEvent { id: 1, bytes: None }]);
    }

    #[test]
    fn newer_round_or_cancel_stops_the_old_one() {
        let t = tempfile::tempdir().unwrap();
        let items: Vec<_> = (0..5)
            .map(|i| {
                let p = t.path().join(format!("{i}.jpg"));
                std::fs::write(&p, jpeg(16, 16)).unwrap();
                (i, Some(p))
            })
            .collect();
        let st = Arc::new(EstimateState::default());
        let (tx, rx) = mpsc::channel();
        let st2 = Arc::clone(&st);
        // 收到第一张后立刻取消：之后不再有结果
        st.start(items, compress(), &GATE, move |e| {
            st2.cancel();
            tx.send(e).unwrap();
        });
        assert_eq!(collect(&rx).len(), 1);
    }

    #[test]
    fn other_params_do_not_start() {
        let st = EstimateState::default();
        let crop = EditParams::Crop {
            rect: glance_imaging::CropRect {
                x: 0,
                y: 0,
                w: 1,
                h: 1,
            },
            quarter_turns: 0,
            flip_h: false,
            flip_v: false,
        };
        assert!(!st.start(vec![(1, None)], crop, &GATE, |_| panic!("不应开始")));
    }
}
