import { create } from "zustand";
import { batchEstimate, batchEstimateCancel } from "../ipc/api";
import type { EditParams, FileId } from "../ipc/types";

/**
 * 批量模式里每张图按当前参数的预估输出大小。`sizes` 里有键表示已算完（null 是算不出），没有键是还在算。
 * 每次 start 作废上一轮：清空结果，迟到的旧结果按轮次丢掉。
 */
interface BatchEstimateState {
  /** 本轮要算的图（处理清单里的）；为空表示没有在算。 */
  ids: FileId[];
  sizes: ReadonlyMap<FileId, number | null>;
}

export const useBatchEstimate = create<BatchEstimateState>(() => ({ ids: [], sizes: new Map() }));

let round = 0;

/** 开始新一轮：ids 按要算的先后排。 */
export function startEstimate(ids: FileId[], params: EditParams): void {
  const mine = ++round;
  useBatchEstimate.setState({ ids, sizes: new Map() });
  if (ids.length === 0) {
    void stopBackend();
    return;
  }
  const onEvent = (e: { id: FileId; bytes: number | null }) => {
    if (mine !== round) return;
    const sizes = new Map(useBatchEstimate.getState().sizes);
    sizes.set(e.id, e.bytes);
    useBatchEstimate.setState({ sizes });
  };
  void Promise.resolve(batchEstimate(ids, params, onEvent)).catch(() => {
    // 命令失败：把还没结果的都标成算不出，免得一直显示“计算中”
    if (mine !== round) return;
    const sizes = new Map(useBatchEstimate.getState().sizes);
    for (const id of ids) if (!sizes.has(id)) sizes.set(id, null);
    useBatchEstimate.setState({ sizes });
  });
}

/** 停止并清空（退出批量模式）。 */
export function stopEstimate(): void {
  round++;
  useBatchEstimate.setState({ ids: [], sizes: new Map() });
  void stopBackend();
}

async function stopBackend(): Promise<void> {
  try {
    await batchEstimateCancel();
  } catch {
    // 后端不在（测试、窗口重载）时无事可做
  }
}

/** 合计：处理清单里已算出的原大小与输出大小之和，以及算完了几张。 */
export function estimateTotals(
  ids: FileId[],
  sizes: ReadonlyMap<FileId, number | null>,
  srcSize: (id: FileId) => number,
): { src: number; out: number; done: number; failed: number } {
  let src = 0;
  let out = 0;
  let done = 0;
  let failed = 0;
  for (const id of ids) {
    if (!sizes.has(id)) continue;
    done++;
    const b = sizes.get(id);
    if (b == null) {
      failed++;
      continue;
    }
    src += srcSize(id);
    out += b;
  }
  return { src, out, done, failed };
}
