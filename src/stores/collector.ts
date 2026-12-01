import { create } from "zustand";
import { collectorRepair, collectorStatus, inboxSeen, inboxUnread, libraryOpenInbox } from "../ipc/api";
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
  apply(e: LibraryEvent): void;
  /** 目录会话换了根（非刷新）时由 catalog.begin 调用 */
  noteRootChange(): void;
}

// 前端不知道收集箱的路径：openInbox 成功后记“待打开”，紧接着到来的那次换根就是它；
// 之后再换根即离开。打开期间新到的图直接算已看过，圆点保持 0。
type Watch = "idle" | "pending" | "open";
let watch: Watch = "idle";
let pendingAt = 0;
const PENDING_MS = 10_000;

const markSeen = () => void Promise.resolve(inboxSeen()).catch(() => {});

export const useCollector = create<CollectorState>((set, get) => {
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
        if (typeof n === "number") set({ inbox: watch === "open" ? 0 : n });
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
      if (ok) {
        watch = "pending";
        pendingAt = Date.now();
        set({ inbox: 0 });
      }
      return ok;
    },
    apply: (e) => {
      if (e.type !== "inbox") return;
      if (watch === "open") {
        set({ inbox: 0 });
        markSeen();
      } else {
        get().setInbox(e.count);
      }
    },
    noteRootChange: () => {
      if (watch === "pending" && Date.now() - pendingAt <= PENDING_MS) {
        watch = "open";
        set({ inbox: 0 });
        markSeen();
      } else {
        watch = "idle";
      }
    },
  };
});

/** 测试用：复位模块级状态 */
export function resetCollectorWatch(): void {
  watch = "idle";
}
