import { connState } from "../shared/conn";
import type { Hello } from "../shared/proto";
import { targetLabel, type Target } from "../shared/targets";

export type MenuItem = chrome.contextMenus.CreateProperties;

export const MENU_ROOT = "glance";
export const MENU_INBOX = "glance:inbox";
export const MENU_PICK = "glance:pick";
export const MENU_INFO = "glance:info";
export const MENU_RECENT = "glance:recent:";

/** 纯函数：按连接状态与最近目标给出右键菜单。 */
export function buildMenu(hello: Hello | null, recent: Target[], msg: (k: string, s?: string) => string = (k, s) => chrome.i18n.getMessage(k, s), helloErr: string | null = null): MenuItem[] {
  const root: MenuItem = { id: MENU_ROOT, title: msg("menu_root"), contexts: ["image"] };
  const child = (i: Partial<MenuItem> & { id: string }): MenuItem => ({ parentId: MENU_ROOT, contexts: ["image"], ...i });
  const conn = connState(hello, helloErr);
  if (conn === "extOld") return [root, child({ id: MENU_INFO, title: msg("menu_extOld") })];
  if (conn === "hostOld") return [root, child({ id: MENU_INFO, title: msg("menu_hostOld") })];
  if (!hello) return [root, child({ id: MENU_INFO, title: msg("menu_noHost") })];
  if (hello.libs.length === 0) return [root, child({ id: MENU_INFO, title: msg("menu_noLibrary") })];
  const items: MenuItem[] = [root, child({ id: MENU_INBOX, title: msg("menu_default", hello.inbox) })];
  recent.slice(0, 3).forEach((t, i) => {
    const title = targetLabel(t, hello, msg);
    if (title) items.push(child({ id: MENU_RECENT + i, title }));
  });
  items.push(child({ id: "glance:sep", type: "separator" }), child({ id: MENU_PICK, title: msg("menu_pick") }));
  return items;
}

let chain: Promise<unknown> = Promise.resolve();

/** 重建右键菜单。调用串行执行，避免 removeAll 与 create 交错造成重复 id。 */
export function applyMenu(items: MenuItem[]): Promise<void> {
  const run = chain.then(async () => {
    await chrome.contextMenus.removeAll();
    for (const it of items) {
      chrome.contextMenus.create(it, () => void chrome.runtime.lastError);
    }
  });
  chain = run.catch(() => undefined);
  return run;
}
