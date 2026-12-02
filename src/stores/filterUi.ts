import { create } from "zustand";

export type PopKey = "tags" | "formats" | "size" | "orient" | "rating" | "time" | "more";

interface FilterUiState {
  /** 当前打开的筛选弹层；anchor 是弹层左上角的参考点（视口坐标）。同一时刻只有一个。 */
  open: { pop: PopKey; anchor: { x: number; y: number } } | null;
  show(pop: PopKey, anchor: { x: number; y: number }): void;
  close(): void;
}

export const useFilterUi = create<FilterUiState>((set) => ({
  open: null,
  show: (pop, anchor) => set({ open: { pop, anchor } }),
  close: () => set((s) => (s.open === null ? s : { open: null })),
}));
