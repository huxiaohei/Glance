import { create } from "zustand";
import { searchProbePath } from "../ipc/api";
import { IS_MAC } from "./keys";
import { similarFromProbe } from "./searchActions";

/** 系统拖放正悬停在搜索框上（搜索框据此描边高亮）。 */
export const useSearchDropOver = create<{ over: boolean }>(() => ({ over: false }));

/**
 * 系统拖放的落点在搜索框矩形内。坐标单位随平台：macOS 上 wry 给的是 AppKit 的点（逻辑像素），
 * Tauri 只是把它包成 PhysicalPosition 并不缩放，所以原样用；Windows（WebView2）给的是客户区物理像素，
 * 要除以 devicePixelRatio。搜索框带 `data-search-box`；
 * 网格被单张或对比视图盖住（.grid-hidden）时不算。
 */
export function dropTargetsSearch(pos: { x: number; y: number }, isMac: boolean = IS_MAC): boolean {
  const el = document.querySelector<HTMLElement>("[data-search-box]");
  if (!el || el.closest(".grid-hidden")) return false;
  const ratio = isMac ? 1 : window.devicePixelRatio || 1;
  const x = pos.x / ratio;
  const y = pos.y / ratio;
  const r = el.getBoundingClientRect();
  return x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;
}

/** 拖到搜索框的文件：路径原样交给后端算指纹（不持久化），成功后查找相似。 */
export function dropOnSearch(path: string): Promise<void> {
  return similarFromProbe(() => searchProbePath(path));
}
