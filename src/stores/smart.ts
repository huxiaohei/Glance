import { create } from "zustand";
import { smartCounts, smartList } from "../ipc/api";
import type { SearchEvent, SmartFolder } from "../ipc/types";

export interface SmartState {
  items: SmartFolder[];
  /** 智能文件夹 id → 张数；第一次算出之前没有。 */
  counts: Map<number, number>;
  /** 启动时拉一次清单与最近的计数，之后靠事件；失败静默。先到的事件不被旧快照覆盖。 */
  init(): Promise<void>;
  apply(e: SearchEvent): void;
}

export const useSmart = create<SmartState>((set) => ({
  items: [],
  counts: new Map(),
  init: async () => {
    const [items, counts] = await Promise.all([
      smartList().catch(() => null),
      smartCounts().catch(() => null),
    ]);
    set((s) => {
      const merged = new Map(s.counts);
      for (const c of counts ?? []) if (!merged.has(c.id)) merged.set(c.id, c.count);
      // 清单：事件先到过的（items 非空）以事件为准
      const list = s.items.length > 0 ? s.items : (items ?? s.items);
      return { items: list, counts: merged };
    });
  },
  apply: (e) => set((s) => {
    switch (e.type) {
      case "smartFolders": {
        const ids = new Set(e.items.map((f) => f.id));
        return { items: e.items, counts: new Map([...s.counts].filter(([id]) => ids.has(id))) };
      }
      case "smartCounts":
        return { counts: new Map(e.items.map((c) => [c.id, c.count])) };
      default:
        return s;
    }
  }),
}));
