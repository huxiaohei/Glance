import { create } from "zustand";

export type PopKey = "tags" | "formats" | "size" | "orient" | "rating" | "time" | "more" | "color";

interface FilterUiState {
  /** 当前打开的筛选弹层；anchor 是弹层左上角的参考点（视口坐标）。同一时刻只有一个。 */
  open: { pop: PopKey; anchor: { x: number; y: number }; index?: number } | null;
  /** index：颜色弹层正在编辑第几个颜色条件（省略为新增）。 */
  show(pop: PopKey, anchor: { x: number; y: number }, index?: number): void;
  close(): void;
}

export const useFilterUi = create<FilterUiState>((set) => ({
  open: null,
  show: (pop, anchor, index) => set({ open: index === undefined ? { pop, anchor } : { pop, anchor, index } }),
  close: () => set((s) => (s.open === null ? s : { open: null })),
}));
