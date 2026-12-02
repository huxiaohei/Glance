import { getCurrentWebview } from "@tauri-apps/api/webview";
import { useEffect, useState } from "react";
import { isOwnDragActive } from "./nativeDrag";
import { openFolder } from "./openFolder";
import { dropOnSearch, dropTargetsSearch, useSearchDropOver } from "./searchDrop";

/**
 * 监听系统拖放（Tauri 原生事件，非 HTML5 DnD）。返回是否正有文件悬停在窗口上。
 * 自己拖出窗口的文件（isOwnDragActive）又回到窗口上时：不显示描边、不打开；leave 照常清掉描边。
 */
export function useFolderDrop(): boolean {
  const [dragging, setDragging] = useState(false);
  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | null = null;
    getCurrentWebview()
      .onDragDropEvent((event) => {
        const p = event.payload;
        const over = useSearchDropOver.setState;
        if (p.type === "leave") {
          setDragging(false);
          over({ over: false });
          return;
        }
        if (isOwnDragActive()) return;
        // 落点在搜索框上：悬停时搜索框描边，落下时不打开文件夹，改为用这张图查找相似
        const onBox = dropTargetsSearch(p.position);
        if (p.type === "enter" || p.type === "over") {
          setDragging(true);
          over({ over: onBox });
        } else {
          setDragging(false);
          over({ over: false });
          if (p.paths.length === 0) return;
          if (onBox) void dropOnSearch(p.paths[0]);
          else void openFolder(p.paths[0]);
        }
      })
      .then((fn) => {
        // StrictMode 会先卸载再挂载：注册完成时若已卸载，立刻取消
        if (cancelled) fn();
        else unlisten = fn;
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);
  return dragging;
}
