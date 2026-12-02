import { searchDupCancel } from "../ipc/api";
import { useSearch } from "../stores/search";

/**
 * 本前端发起的查重的运行状态（后端同一时刻只有一个查重，dupProgress 事件又不带会话代号）。
 * 只有登记过的运行期间才采用进度事件；结束、失败、取消都要清掉。
 */
let runId = 0;

/** 开始一次查重运行，返回它的号；之后用同一个号结束。 */
export function startDupRun(): number {
  runId++;
  useSearch.getState().setDupRunning(true);
  return runId;
}

/** 结束自己的那一次；期间已被取消或被新的运行取代的不动。 */
export function endDupRun(id: number): void {
  if (id === runId) useSearch.getState().setDupRunning(false);
}

/** 有查重在算就取消（后端放弃它，不开会话）；没有则什么都不做。换目录与开始别的搜索前调用。 */
export function cancelDupRun(): void {
  if (!useSearch.getState().dupRunning) return;
  runId++;
  useSearch.getState().setDupRunning(false);
  void searchDupCancel().catch(() => {});
}
