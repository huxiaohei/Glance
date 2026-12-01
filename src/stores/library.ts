import { create } from "zustand";
import type { LibraryEvent, LibraryInfo, RootLib, TagInfo } from "../ipc/types";

export interface LibraryState {
  libraries: LibraryInfo[];
  /** 与 useCatalog 的会话代号同步（catalog.begin 调 begin） */
  generation: number;
  rootLibs: RootLib[];
  /** null 表示还没取或已失效，用到时再向后端要 */
  tags: TagInfo[] | null;
  begin(generation: number): void;
  setTags(t: TagInfo[] | null): void;
  apply(e: LibraryEvent): void;
}

export const useLibrary = create<LibraryState>((set) => ({
  libraries: [],
  generation: 0,
  rootLibs: [],
  tags: null,
  begin: (generation) => set({ generation, rootLibs: [] }),
  setTags: (tags) => set({ tags }),
  apply: (e) =>
    set((s) => {
      switch (e.type) {
        case "libraries":
          return { libraries: e.items };
        case "rootLibs":
          return e.generation === s.generation ? { rootLibs: e.items } : s;
        case "tags":
          return s.tags === null ? s : { tags: null };
        default:
          return s;
      }
    }),
}));
