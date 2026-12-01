import { create } from "zustand";
import { collectorRepair, collectorStatus, inboxUnread, libraryOpenInbox } from "../ipc/api";
import type { CollectorInfo, CollectorStatus, LibraryEvent } from "../ipc/types";

export interface CollectorState {
  status: CollectorStatus | null;
  storeReady: { chrome: boolean; edge: boolean };
  /** 收集箱里还没看过的新图数 */
  inbox: number;
  refresh(): Promise<void>;
  repair(): Promise<void>;
  setInbox(n: number): void;
  /** 启动时取一次初始计数 */
  loadInbox(): Promise<void>;
  openInbox(): Promise<boolean>;
  /** inbox 事件设置计数；“正开着收集箱时不计数”由后端判断 */
  apply(e: LibraryEvent): void;
}

export const useCollector = create<CollectorState>((set) => {
  const take = (info: CollectorInfo | undefined) => {
    if (info && info.status) set({ status: info.status, storeReady: info.storeReady });
  };
  return {
    status: null,
    storeReady: { chrome: false, edge: false },
    inbox: 0,
    refresh: async () => {
      try {
        take(await collectorStatus());
      } catch {
        /* 保持原状 */
      }
    },
    repair: async () => {
      try {
        take(await collectorRepair());
      } catch {
        /* 保持原状 */
      }
    },
    setInbox: (n) => set({ inbox: n }),
    loadInbox: async () => {
      try {
        const n = await inboxUnread();
        if (typeof n === "number") set({ inbox: n });
      } catch {
        /* 保持原状 */
      }
    },
    openInbox: async () => {
      let ok = false;
      try {
        ok = (await libraryOpenInbox()) === true;
      } catch {
        ok = false;
      }
      if (ok) set({ inbox: 0 });
      return ok;
    },
    apply: (e) => {
      if (e.type === "inbox") set({ inbox: e.count });
    },
  };
});
