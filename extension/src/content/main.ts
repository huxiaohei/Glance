// 页面脚本：单文件 IIFE。子框架只响应取图（blob: 图片只有它自己的框架取得到）；界面只在顶层框架挂。
import { toBase64 } from "../shared/base64";
import type { CollectMsg, DirsMsg, FetchMsg, FetchReply, PickMsg, StateMsg, StateReply, ToastMsg } from "../shared/messages";
import { targetLabel, type Target } from "../shared/targets";
import { installDropZone } from "./dropZone";
import { openPicker } from "./picker";
import { mountHost } from "./shadow";
import { showToast } from "./toast";

const msg = (k: string) => chrome.i18n.getMessage(k);
const isTop = window === window.top;

async function fetchHere(url: string): Promise<FetchReply> {
  try {
    const res = await fetch(url);
    if (!res.ok) return { ok: false };
    return { ok: true, data: toBase64(new Uint8Array(await res.arrayBuffer())) };
  } catch {
    return { ok: false };
  }
}

const ask = <T>(m: StateMsg | DirsMsg): Promise<T> => chrome.runtime.sendMessage(m) as Promise<T>;

function collect(src: string, target: Target) {
  const m: CollectMsg = {
    type: "glance:collect",
    items: [{ src }],
    target,
    group: crypto.randomUUID(),
    pageUrl: location.href,
    title: document.title,
  };
  void chrome.runtime.sendMessage(m).catch(() => undefined);
}

chrome.runtime.onMessage.addListener((m: FetchMsg | ToastMsg | PickMsg, _sender, sendResponse) => {
  switch (m?.type) {
    case "glance:fetch":
      void fetchHere(m.url).then(sendResponse);
      return true;
    case "glance:toast":
      if (isTop) showToast(mountHost(), m.text, undefined, m.kind === "error" ? "error" : "ok");
      sendResponse();
      return true;
    case "glance:pick": {
      if (!isTop) {
        sendResponse();
        return true;
      }
      const src = m.src;
      void (async () => {
        try {
          const s = await ask<StateReply>({ type: "glance:state" });
          if (!s?.hello) return;
          const dirs = async (lib: string, rel: string) => {
            const r = await ask<{ ok: boolean; dirs?: string[] }>({ type: "glance:dirs", lib, rel });
            return r?.ok && r.dirs ? r.dirs : [];
          };
          const t = await openPicker(mountHost(), s.hello, dirs);
          if (t) collect(src, t);
        } catch {
          /* 后台不在或页面已关 */
        } finally {
          sendResponse();
        }
      })();
      return true;
    }
  }
});

if (isTop) {
  let hello: StateReply["hello"] = null;
  const label = (t: Target) => (hello ? targetLabel(t, hello, msg) || msg("picker_unknown") : "");
  installDropZone(
    document,
    mountHost, // 第一次需要界面时才挂宿主
    async () => {
      const s = await ask<StateReply>({ type: "glance:state" });
      hello = s?.hello ?? null;
      if (!s?.hello || s.hello.libs.length === 0) return [];
      return [{ lib: null, rel: "" }, ...s.recent.slice(0, 2)];
    },
    collect,
    label,
  );
}
