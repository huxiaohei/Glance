import { HostClient } from "../shared/client";
import { isRevealToken, type CollectMsg, type CollectPageMsg, type CountReply, type DirsMsg, type CountMsg, type PageToBackground, type PickMsg, type RevealMsg, type StateReply, type TreeMsg } from "../shared/messages";
import type { Hello, HelloInfo } from "../shared/proto";
import type { Target } from "../shared/targets";
import { isCollectFromMsg, isShotMsg, isTarget } from "../shared/popupMsgs";
import { errorMessageKey } from "../shared/errors";
import { newGroupId } from "../shared/groupId";
import { shotStamp } from "../shared/stitch";
import { captureFullPage, captureRegion, captureVisible, selectRegionIn } from "./capture";
import { collectBatch, collectOne, toastTop, type Deps } from "./collect";
import { applyMenu, buildMenu, MENU_INBOX, MENU_PICK, MENU_RECENT } from "./menu";
import { getState, setHello } from "./state";
import { sendToTab } from "../shared/tabSend";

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
  await setHello(null, (r as { code?: string }).code);
  await rebuildMenu();
  return null;
}

/** 按存下的 hello 与最近目标重建菜单（不联系 Glance）。 */
async function rebuildMenu() {
  const { hello, helloErr, recent } = await getState();
  await applyMenu(buildMenu(hello, recent, msg, helloErr));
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

/** 让顶层框架打开“收集本页图片”弹层；`target` 是弹出面板里选的目标，弹层里先选中它。 */
export async function openCollectPage(tabId: number, target?: Target): Promise<void> {
  const m: CollectPageMsg = target ? { type: "glance:collectPage", target } : { type: "glance:collectPage" };
  try {
    await sendToTab(tabId, m, 0);
  } catch {
    /* 页面没有脚本（如浏览器内部页） */
  }
}

const deps: Deps = { client, rebuildMenu, msg };

let shooting = false;

/** 截图并收进 Glance。 */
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
        await sendToTab(tabId, m, 0); // 界面只在顶层框架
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
const validCollect = (m: any): m is CollectMsg =>
  Array.isArray(m.items) &&
  m.items.every((i: any) => i && isStr(i.src) && (i.shot === undefined || isStr(i.shot))) &&
  isTarget(m.target) &&
  isStr(m.group) &&
  isStr(m.pageUrl) &&
  isStr(m.title) &&
  (m.tags === undefined || (Array.isArray(m.tags) && m.tags.length <= 500 && m.tags.every(isStr)));

async function activeTabId(): Promise<number | undefined> {
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  return tab?.id;
}

/** 弹出面板来的消息：发送者是扩展自己的页面（没有 tab）。 */
const fromExtensionPage = (sender: { id?: string }) => sender.id === undefined || sender.id === chrome.runtime.id;

chrome.runtime.onMessage.addListener((m: PageToBackground, sender, sendResponse) => {
  const s = sender as { tab?: { id?: number }; frameId?: number; id?: string };
  const tabId = s.tab?.id;
  switch (m?.type) {
    case "glance:hello":
      if (tabId !== undefined || !fromExtensionPage(s)) return;
      void (async () => {
        try {
          const c = await client();
          if (c.closed) await setHello(null, "disconnected");
          else await sayHello(c);
        } catch {
          await setHello(null, "disconnected");
        }
        const st = await getState();
        sendResponse({ hello: st.hello, helloErr: st.helloErr, recent: st.recent, tags: st.tags } satisfies StateReply);
      })();
      return true;
    case "glance:collectPageFrom":
      if (tabId !== undefined || !fromExtensionPage(s) || !isCollectFromMsg(m)) return;
      void activeTabId()
        .then((id) => (id === undefined ? undefined : openCollectPage(id, m.target)))
        .catch(() => undefined);
      return;
    case "glance:shot": {
      if (tabId !== undefined || !fromExtensionPage(s) || !isShotMsg(m)) return;
      const sm = m;
      void activeTabId()
        .then((id) => (id === undefined ? undefined : startShot(id, sm.mode, sm.target)))
        .catch(() => undefined);
      return;
    }
    case "glance:countImages":
      if (tabId !== undefined || !fromExtensionPage(s)) return;
      void (async () => {
        const id = await activeTabId();
        let count: number | null = null;
        if (id !== undefined) {
          try {
            const r = await sendToTab<CountReply | undefined>(id, { type: "glance:countImages" } satisfies CountMsg, 0);
            if (r && typeof r.count === "number") count = r.count;
          } catch {
            /* 没有页面脚本 */
          }
        }
        sendResponse(count === null ? { count: null } : { count });
      })();
      return true;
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
    case "glance:tree": {
      const d = m as TreeMsg;
      if (!isStr(d.lib)) return;
      void client()
        .then((c) => c.tree(d.lib))
        .catch(() => ({ ok: false, code: "disconnected" }))
        .then(sendResponse);
      return true;
    }
    case "glance:reveal": {
      const d = m as RevealMsg;
      if (!isRevealToken(d.token)) return;
      void client()
        .then((c) => c.reveal(d.token))
        .catch(() => ({ ok: false, code: "disconnected" }))
        .then(sendResponse);
      return true;
    }
  }
});
