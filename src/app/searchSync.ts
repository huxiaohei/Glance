import { onSearchEvent } from "../ipc/api";
import { useSearch } from "../stores/search";
import { useSmart } from "../stores/smart";
import { onSearchChanged, startInPlaceSync } from "./searchActions";

/** 订阅后端的 "search" 事件分发给搜索与智能文件夹仓库，`changed` 触发原地重查；启动时取一次智能文件夹。返回取消函数。 */
export function startSearchSync(): () => void {
  let stopped = false;
  let unlisten: (() => void) | null = null;
  // onSearchEvent 不是函数（部分测试只模拟了一部分接口）时不订阅；真实的订阅失败要记录
  const subscribe = typeof onSearchEvent === "function" ? onSearchEvent : null;
  void subscribe?.((e) => {
    useSearch.getState().apply(e);
    useSmart.getState().apply(e);
    if (e.type === "changed") onSearchChanged();
  })
    ?.then((fn) => {
      if (stopped) fn();
      else unlisten = fn;
    })
    .catch((err) => console.error("search event subscription failed", err));
  void useSmart.getState().init().catch(() => {});
  const stopInPlace = startInPlaceSync();
  return () => {
    stopped = true;
    stopInPlace();
    unlisten?.();
  };
}
