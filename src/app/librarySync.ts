import { libraryList, libraryPoke, onLibraryEvent } from "../ipc/api";
import { useAnnots } from "../stores/annots";
import { useLibrary } from "../stores/library";

/** 取一次素材库清单；订阅后端的 "library" 事件分发给两个仓库；窗口获得焦点时让后端检查外部改动。返回取消函数。 */
export function startLibrarySync(): () => void {
  let stopped = false;
  let unlisten: (() => void) | null = null;
  void onLibraryEvent((e) => {
    useLibrary.getState().apply(e);
    useAnnots.getState().apply(e);
    // notice：这里先不出界面，任务 10、11 再接提示条
  })
    .then((fn) => {
      if (stopped) fn();
      else unlisten = fn;
    })
    .catch(() => {});
  libraryList()
    .then((items) => {
      if (!stopped) useLibrary.getState().apply({ type: "libraries", items });
    })
    .catch(() => {});
  const onFocus = () => void libraryPoke().catch(() => {});
  window.addEventListener("focus", onFocus);
  return () => {
    stopped = true;
    window.removeEventListener("focus", onFocus);
    unlisten?.();
  };
}
