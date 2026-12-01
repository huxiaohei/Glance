import { create } from "zustand";

interface TagManagerState {
  open: boolean;
  show(): void;
  close(): void;
}

/** 标签管理面板（设计 12.6）的开合。 */
export const useTagManager = create<TagManagerState>((set) => ({
  open: false,
  show: () => set({ open: true }),
  close: () => set({ open: false }),
}));
