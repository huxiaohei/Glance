import { create } from "zustand";
import type { AnnotBrief, FileId, LibraryEvent } from "../ipc/types";

export interface AnnotsState {
  generation: number;
  map: ReadonlyMap<FileId, AnnotBrief>;
  /** 新会话：清空并记下代号，之后只收这个代号的事件。 */
  begin(generation: number): void;
  apply(e: LibraryEvent): void;
}

export const useAnnots = create<AnnotsState>((set) => ({
  generation: 0,
  map: new Map(),
  begin: (generation) => set({ generation, map: new Map() }),
  apply: (e) =>
    set((s) => {
      switch (e.type) {
        case "annots": {
          if (e.generation !== s.generation || e.items.length === 0) return s;
          const map = new Map(s.map);
          for (const a of e.items) map.set(a.id, a);
          return { map };
        }
        case "annotsCleared": {
          if (e.generation !== s.generation || !e.ids.some((id) => s.map.has(id))) return s;
          const map = new Map(s.map);
          for (const id of e.ids) map.delete(id);
          return { map };
        }
        default:
          return s;
      }
    }),
}));
