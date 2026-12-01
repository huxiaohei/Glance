// 测试用：全局假 chrome（storage 与 tabs.sendMessage）。
import { vi } from "vitest";

export function stubChrome() {
  const store: Record<string, any> = {};
  const sent: { tabId: number; msg: any; opts?: any }[] = [];
  const pageReply = { current: (_m: any): any => undefined as any };
  (globalThis as any).chrome = {
    storage: {
      local: {
        get: async (keys?: string | string[]) => {
          const ks = keys == null ? Object.keys(store) : Array.isArray(keys) ? keys : [keys];
          return Object.fromEntries(ks.filter((k) => k in store).map((k) => [k, structuredClone(store[k])]));
        },
        set: async (o: Record<string, unknown>) => void Object.assign(store, structuredClone(o)),
        remove: async (k: string | string[]) => void [k].flat().forEach((x) => delete store[x]),
      },
    },
    tabs: {
      sendMessage: vi.fn(async (tabId: number, msg: any, opts?: any) => {
        sent.push({ tabId, msg, opts });
        return pageReply.current(msg);
      }),
    },
    i18n: { getMessage: (k: string, s?: string | string[]) => [k, ...[s ?? []].flat()].join("|") },
  };
  return { store, sent, pageReply };
}
