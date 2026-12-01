import { create } from "zustand";
import type { FileId } from "../ipc/types";

export interface TagEditorOpen {
  ids: FileId[];
  /** 弹层左上角的参考点（视口坐标），弹层会夹在窗口内 */
  anchor: { x: number; y: number };
}

interface TagEditorState {
  open: TagEditorOpen | null;
  show(ids: FileId[], anchor: { x: number; y: number }): void;
  close(): void;
}

/** 网格里的加标签弹层（设计 12.4）。同一时刻只有一个。 */
export const useTagEditor = create<TagEditorState>((set) => ({
  open: null,
  show: (ids, anchor) => set({ open: { ids: [...ids], anchor } }),
  close: () => set((s) => (s.open === null ? s : { open: null })),
}));
