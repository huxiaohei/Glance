import { create } from "zustand";
import type { FileId } from "../ipc/types";

export interface TagEditorOpen {
  ids: FileId[];
  /** 弹层左上角的参考点（视口坐标），弹层会夹在窗口内 */
  anchor: { x: number; y: number };
  /** 这次打开期间第一次改动拿到的撤销号，之后的改动都 extend 到它上面 */
  token: number | null;
}

interface TagEditorState {
  open: TagEditorOpen | null;
  show(ids: FileId[], anchor: { x: number; y: number }): void;
  close(): void;
  setToken(t: number): void;
}

/** 网格里的加标签弹层（设计 12.4）。同一时刻只有一个。 */
export const useTagEditor = create<TagEditorState>((set) => ({
  open: null,
  show: (ids, anchor) => set({ open: { ids: [...ids], anchor, token: null } }),
  close: () => set((s) => (s.open === null ? s : { open: null })),
  setToken: (token) => set((s) => (s.open === null || s.open.token === token ? s : { open: { ...s.open, token } })),
}));
