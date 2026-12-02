import { create } from "zustand";
import type { FileId } from "../ipc/types";
import type { ImageList } from "../lib/deriveList";
import type { GridLayout } from "../lib/gridLayout";

export interface GridCtx {
  list: ImageList;
  layout: GridLayout;
  reveal: (id: FileId) => void;       // 把这张图滚入可见范围
  scrollTop: () => number;            // 网格当前的滚动位置（进入搜索会话时暂存）
}

export const EMPTY_GRID_CTX: GridCtx = {
  list: { ids: [], groups: [], groupBy: "dir" },
  layout: { columns: 1, rows: [], totalHeight: 0 },
  reveal: () => {},
  scrollTop: () => 0,
};

/** GridView 每次 list 或 layout 变化时写入，供命令与指针处理读取。 */
export const useGridCtx = create<GridCtx>(() => EMPTY_GRID_CTX);

/**
 * 清空搜索恢复暂存时要写回的滚动位置：按目录会话的代号记，GridView 在该会话第一次有布局后取走并写回。
 * 模块级：与 GridView 里的 follow 同理，切换语言重挂视图树不丢；换了代号的旧值不会被取走。
 */
let pendingScroll: { generation: number; top: number } | null = null;

export function setPendingScroll(generation: number, top: number): void {
  pendingScroll = { generation, top };
}

/** 取走 generation 对应的滚动位置；没有或代号不符时 null（代号不符的旧值一并丢掉）。 */
export function takePendingScroll(generation: number): number | null {
  const p = pendingScroll;
  if (p === null) return null;
  if (p.generation !== generation) {
    if (p.generation < generation) pendingScroll = null;
    return null;
  }
  pendingScroll = null;
  return p.top;
}
