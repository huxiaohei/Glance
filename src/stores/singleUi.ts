import { create } from "zustand";

interface SingleUiState {
  infoOpen: boolean;
  /** 按 T 请求聚焦详情面板里的“添加标签”输入；输入框聚焦后清掉 */
  tagFocusPending: boolean;
  toggleInfo(): void;
  /** 打开详情面板（已开则不动）并请求聚焦标签输入 */
  focusTags(): void;
  clearTagFocus(): void;
}

/** 单张视图的界面状态，一次应用运行内保持（离开再进入仍是上次的样子）。 */
export const useSingleUi = create<SingleUiState>((set) => ({
  infoOpen: false,
  tagFocusPending: false,
  toggleInfo: () => set((s) => ({ infoOpen: !s.infoOpen })),
  focusTags: () => set({ infoOpen: true, tagFocusPending: true }),
  clearTagFocus: () => set((s) => (s.tagFocusPending ? { tagFocusPending: false } : s)),
}));
