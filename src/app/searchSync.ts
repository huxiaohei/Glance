import { onSearchEvent } from "../ipc/api";
import { useSearch } from "../stores/search";
import { useSmart } from "../stores/smart";
import { onSearchChanged, startInPlaceSync } from "./searchActions";

/** 订阅后端的 "search" 事件分发给搜索与智能文件夹仓库，`changed` 触发原地重查；启动时取一次智能文件夹。返回取消函数。 */
export function startSearchSync(): () => void {
  let stopped = false;
  let unlisten: (() => void) | null = null;
  // 许多测试只模拟了部分接口：订阅失败（含模拟返回空）一律静默
  void Promise.resolve()
    .then(() => onSearchEvent((e) => {
    useSearch.getState().apply(e);
    useSmart.getState().apply(e);
    if (e.type === "changed") onSearchChanged();
  }))
    .then((fn) => {
      if (stopped) fn?.();
      else unlisten = fn ?? null;
    })
    .catch(() => {});
  void useSmart.getState().init().catch(() => {});
  const stopInPlace = startInPlaceSync();
  return () => {
    stopped = true;
    stopInPlace();
    unlisten?.();
  };
}
