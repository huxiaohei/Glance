import { HostClient } from "../shared/client";
import type { CollectMsg, CollectPageMsg, DirsMsg, PageToBackground, PickMsg, StateReply } from "../shared/messages";
import type { Hello, HelloInfo } from "../shared/proto";
import type { Target } from "../shared/targets";
import { errorMessageKey } from "../shared/errors";
import { newGroupId } from "../shared/groupId";
import { shotStamp } from "../shared/stitch";
import { captureFullPage, captureRegion, captureVisible, selectRegionIn } from "./capture";
import { collectBatch, collectOne, toastTop, type Deps } from "./collect";
import { applyMenu, buildMenu, MENU_INBOX, MENU_PICK, MENU_RECENT } from "./menu";
import { getState, setHello } from "./state";

const msg = (k: string, s?: string | string[]) => chrome.i18n.getMessage(k, s);

function helloInfo(): HelloInfo {
  const ua = typeof navigator === "undefined" ? "" : navigator.userAgent;
  return {
    ext: chrome.runtime.getManifest().version,
    browser: /\bEdg\//.test(ua) ? "edge" : "chrome",
    lang: chrome.i18n.getUILanguage(),
  };
}

let current: HostClient | null = null;

/** 连接已断开或超时则重建；新连接先 `hello` 一次并存下结果。 */
async function client(): Promise<HostClient> {
  if (current && !current.closed) return current;
  const c = new HostClient((n) => chrome.runtime.connectNative(n) as any);
  current = c;
  await sayHello(c);
  return c;
}

async function sayHello(c: HostClient): Promise<Hello | null> {
  const r = await c.hello(helloInfo());
  if (r.ok) {
    const { ok: _ok, ...hello } = r as any;
    await setHello(hello as Hello);
    await rebuildMenu();
    return hello as Hello;
  }
  await setHello(null);
  await rebuildMenu();
  return null;
}

/** 按存下的 hello 与最近目标重建菜单（不联系 Glance）。 */
async function rebuildMenu() {
  const { hello, recent } = await getState();
  await applyMenu(buildMenu(hello, recent, msg));
}

/** 安装、启动、浏览器启动时：连一次 Glance 并重建菜单。 */
let refreshing: Promise<void> | null = null;
function refresh(): Promise<void> {
  // onInstalled、onStartup 与顶层调用常同时到达：合并成一次
  refreshing ??= doRefresh().finally(() => (refreshing = null));
  return refreshing;
}

async function doRefresh() {
  try {
    if (current && !current.closed) await sayHello(current);
    else await client();
  } catch {
    await setHello(null);
    await rebuildMenu();
  }
}

/** 让顶层框架打开“收集本页图片”弹层（弹出面板的按钮在任务 19 接上）。 */
export async function openCollectPage(tabId: number): Promise<void> {
  const m: CollectPageMsg = { type: "glance:collectPage" };
  try {
    await chrome.tabs.sendMessage(tabId, m, { frameId: 0 });
  } catch {
    /* 页面没有脚本（如浏览器内部页） */
  }
}

const deps: Deps = { client, rebuildMenu, msg };

let shooting = false;

/** 截图并收进 Glance（弹出面板的按钮在任务 19 接上）。 */
export async function startShot(
  tabId: number,
  mode: "region" | "visible" | "full",
  target: Target = { lib: null, rel: "" },
): Promise<void> {
  if (shooting) return;
  shooting = true;
  const top = { id: tabId, frameId: 0 };
  try {
    let bytes: Uint8Array;
    let truncated = false;
    try {
      if (mode === "region") {
        const sel = await selectRegionIn(tabId, msg("shot_regionHint"));
        if (!sel?.rect) return; // 取消
        bytes = await captureRegion(tabId, sel.rect, sel.dpr);
      } else if (mode === "visible") {
        bytes = await captureVisible(tabId);
      } else {
        ({ bytes, truncated } = await captureFullPage(tabId));
      }
    } catch (e) {
      const changed = (e as Error)?.message === "tabChanged";
      await toastTop(top, "error", changed ? msg("shot_tabChanged") : msg(errorMessageKey("unknown")));
      return;
    }
    const tab = await chrome.tabs.get(tabId).catch(() => ({}) as chrome.Tab);
    const r = await collectOne(
      { src: "", pageUrl: tab.url ?? "", title: tab.title ?? "", target, group: newGroupId(), shot: shotStamp(new Date()), bytes },
      top,
      deps,
      { silent: true },
    );
    if (!r.ok) {
      await toastTop(top, "error", msg(errorMessageKey(r.code)));
      return;
    }
    let text = msg(r.status === "saved" ? "toast_saved" : "toast_exists", [r.place, r.name]);
    if (truncated) text += `  ${msg("shot_truncated")}`;
    await toastTop(top, r.status === "saved" ? "saved" : "exists", text);
  } finally {
    shooting = false;
  }
}

chrome.runtime.onInstalled.addListener(() => void refresh());
chrome.runtime.onStartup.addListener(() => void refresh());
// service worker 被唤醒执行到这里也同步一次菜单（浏览器可能保留了旧菜单）
void refresh();

chrome.contextMenus.onClicked.addListener((info, tab) => {
  void (async () => {
    const tabId = tab?.id;
    const src = info.srcUrl;
    if (tabId === undefined || !src) return;
    const id = String(info.menuItemId);
    if (id === MENU_PICK) {
      const m: PickMsg = { type: "glance:pick", src };
      try {
        await chrome.tabs.sendMessage(tabId, m, { frameId: 0 }); // 界面只在顶层框架
      } catch {
        /* 页面没有脚本 */
      }
      return;
    }
    let target: Target | undefined;
    if (id === MENU_INBOX) target = { lib: null, rel: "" };
    else if (id.startsWith(MENU_RECENT)) target = (await getState()).recent[Number(id.slice(MENU_RECENT.length))];
    if (!target) return; // 说明项等：不做事
    await collectOne(
      { src, pageUrl: info.pageUrl ?? tab?.url ?? "", title: tab?.title ?? "", target, group: crypto.randomUUID() },
      { id: tabId, frameId: info.frameId ?? 0 },
      deps,
    );
  })().catch(() => undefined);
});

const isStr = (x: unknown): x is string => typeof x === "string";
const isTarget = (t: any): t is Target =>
  !!t && (t.lib === null || isStr(t.lib)) && isStr(t.rel);
const validCollect = (m: any): m is CollectMsg =>
  Array.isArray(m.items) &&
  m.items.every((i: any) => i && isStr(i.src) && (i.shot === undefined || isStr(i.shot))) &&
  isTarget(m.target) &&
  isStr(m.group) &&
  isStr(m.pageUrl) &&
  isStr(m.title) &&
  (m.tags === undefined || (Array.isArray(m.tags) && m.tags.length <= 500 && m.tags.every(isStr)));

chrome.runtime.onMessage.addListener((m: PageToBackground, sender, sendResponse) => {
  const s = sender as { tab?: { id?: number }; frameId?: number };
  const tabId = s.tab?.id;
  switch (m?.type) {
    case "glance:collect":
      if (tabId === undefined || !validCollect(m)) return;
      void collectBatch(m, { id: tabId, frameId: s.frameId ?? 0 }, deps)
        .catch(() => ({ saved: 0, exists: 0, failed: m.items.length }))
        .then(sendResponse);
      return true;
    case "glance:state":
      void getState().then((s) => sendResponse({ hello: s.hello, recent: s.recent, tags: s.tags } satisfies StateReply));
      return true;
    case "glance:dirs": {
      const d = m as DirsMsg;
      if (!isStr(d.lib) || !isStr(d.rel)) return;
      void client()
        .then((c) => c.dirs(d.lib, d.rel))
        .catch(() => ({ ok: false, code: "disconnected" }))
        .then(sendResponse);
      return true;
    }
  }
});
