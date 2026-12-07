import { create } from "zustand";
import type { LibraryEvent, LibraryInfo, RootLib, TagInfo } from "../ipc/types";

export interface LibraryState {
  libraries: LibraryInfo[];
  /** 与 useCatalog 的会话代号同步（catalog.begin 调 begin） */
  generation: number;
  rootLibs: RootLib[];
  /** 会话根就是默认库的收集箱（随 rootLibs 事件更新） */
  rootIsInbox: boolean;
  /** 默认库的收集箱相对会话根的写法；根就是收集箱为 ""，不在根下或没有为 null */
  rootInboxRel: string | null;
  /** null 表示还没取或已失效，用到时再向后端要 */
  tags: TagInfo[] | null;
  /** 每收到一次 tags 事件加一（全局缓存已失效时也变），按范围自取标签的地方据此重取 */
  tagsRev: number;
  /** keep（刷新）时保留 rootLibs，等新代号的第一条 RootLibs 替换；先于 begin 到达的新代号 RootLibs 在这里补上。 */
  begin(generation: number, keep?: boolean): void;
  setTags(t: TagInfo[] | null): void;
  apply(e: LibraryEvent): void;
}

// 比当前代号新的 RootLibs 先放这里（只留最新代号的最后一条）
let pending: { generation: number; items: RootLib[]; inbox: boolean; inboxRel: string | null } | null = null;

export const useLibrary = create<LibraryState>((set) => ({
  libraries: [],
  generation: 0,
  rootLibs: [],
  rootIsInbox: false,
  rootInboxRel: null,
  tags: null,
  tagsRev: 0,
  begin: (generation, keep) => {
    const mine = pending && pending.generation === generation ? pending.items : null;
    const got = pending && pending.generation === generation ? pending : null;
    if (pending && pending.generation <= generation) pending = null;
    set((s) => ({
      generation,
      rootLibs: mine ?? (keep ? s.rootLibs : []),
      rootIsInbox: got ? got.inbox : keep ? s.rootIsInbox : false,
      rootInboxRel: got ? got.inboxRel : keep ? s.rootInboxRel : null,
    }));
  },
  setTags: (tags) => set({ tags }),
  apply: (e) =>
    set((s) => {
      switch (e.type) {
        case "libraries":
          return { libraries: e.items };
        case "rootLibs":
          if (e.generation > s.generation) {
            if (!pending || e.generation >= pending.generation) pending = { generation: e.generation, items: e.items, inbox: e.inbox, inboxRel: e.inboxRel ?? null };
            return s;
          }
          return e.generation === s.generation ? { rootLibs: e.items, rootIsInbox: e.inbox, rootInboxRel: e.inboxRel ?? null } : s;
        case "tags":
          return { tags: null, tagsRev: s.tagsRev + 1 };
        default:
          return s;
      }
    }),
}));
