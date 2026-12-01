import { create } from "zustand";
import type { AnnotBrief, FileId, LibraryEvent } from "../ipc/types";

type Ev = Extract<LibraryEvent, { type: "annots" | "annotsCleared" }>;

export interface AnnotsState {
  generation: number;
  map: ReadonlyMap<FileId, AnnotBrief>;
  /** 保留旧表等新代号的整份快照：第一条 annots 整体替换，之后增量合并。 */
  awaitingSnapshot: boolean;
  /**
   * 新会话。keep（刷新）时保留旧表不清空；否则清空。
   * 先于 begin 到达的新代号事件会在这里按序补上。
   */
  begin(generation: number, keep?: boolean): void;
  apply(e: LibraryEvent): void;
}

// 比当前代号新的事件先放这里（只留最新一个代号，按到达顺序）；不进状态，不触发渲染。
let pending: { generation: number; events: Ev[] } | null = null;

function buffer(e: Ev) {
  if (pending && e.generation < pending.generation) return;
  if (!pending || e.generation > pending.generation) pending = { generation: e.generation, events: [] };
  pending.events.push(e);
}

export const useAnnots = create<AnnotsState>((set, get) => ({
  generation: 0,
  map: new Map(),
  awaitingSnapshot: false,
  begin: (generation, keep) => {
    const mine = pending && pending.generation === generation ? pending.events : [];
    if (pending && pending.generation <= generation) pending = null;
    set((s) => ({
      generation,
      map: keep ? s.map : new Map(),
      awaitingSnapshot: keep === true,
    }));
    for (const e of mine) get().apply(e);
  },
  apply: (e) => {
    if ((e.type === "annots" || e.type === "annotsCleared") && e.generation > get().generation) {
      buffer(e);
      return;
    }
    set((s) => {
      switch (e.type) {
        case "annots": {
          if (e.generation !== s.generation) return s;
          if (s.awaitingSnapshot) return { map: new Map(e.items.map((a) => [a.id, a])), awaitingSnapshot: false };
          if (e.items.length === 0) return s;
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
    });
  },
}));
