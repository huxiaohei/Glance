// 页面脚本：单文件 IIFE。子框架只响应取图（blob: 图片只有它自己的框架取得到）；界面只在顶层框架挂。
import { MAX_BYTES, readCapped } from "../background/fetchImage";
import { toBase64 } from "../shared/base64";
import { newGroupId } from "../shared/groupId";
import type { CollectMsg, CollectPageMsg, CountMsg, FullPrepareMsg, FullRestoreMsg, FullScrollMsg, HideUiMsg, RegionReply, SelectRegionMsg, DirsMsg, FetchMsg, FetchReply, PickMsg, RevealMsg, TreeMsg, StateMsg, StateReply, ToastMsg } from "../shared/messages";
import { dialogTargets, targetLabel, type Target } from "../shared/targets";
import type { Reply, TreeList } from "../shared/proto";
import { getDragPanel } from "../shared/storage";
import { findCandidates, type Candidate } from "../shared/pageImages";
import { openCollectDialog } from "./collectDialog";
import { installDropPanel } from "./dropPanel";
import { installDropZone } from "./dropZone";
import { TreeCache } from "./panelModel";
import { openPicker } from "./picker";
import { restoreFull, prepareFull, scrollFull } from "./fullPage";
import { selectRegion } from "./region";
import { mountHost, setHostHidden } from "./shadow";
import { showToast } from "./toast";
import { claimInstance } from "./instance";

const msg = (k: string) => chrome.i18n.getMessage(k);
const isTop = window === window.top;

async function fetchHere(url: string): Promise<FetchReply> {
  try {
    // 页面自己的 fetch：同源带 cookie，跨源受 CORS 限制，显式写上 same-origin 以免误会
    const res = await fetch(url, { credentials: "same-origin" });
    if (!res.ok) return { ok: false };
    const len = Number(res.headers.get("content-length"));
    if (Number.isFinite(len) && len > MAX_BYTES) return { ok: false };
    return { ok: true, data: toBase64(await readCapped(res, MAX_BYTES)) };
  } catch {
    return { ok: false };
  }
}

const ask = <T>(m: StateMsg | DirsMsg | TreeMsg): Promise<T> => chrome.runtime.sendMessage(m) as Promise<T>;

/** 让 Glance 打开刚收的图；应答缺失、发送出错或失败都提示去 Glance 里看。 */
async function reveal(token: string) {
  let ok = false;
  try {
    const r = (await chrome.runtime.sendMessage({ type: "glance:reveal", token } satisfies RevealMsg)) as { ok?: boolean } | undefined;
    ok = r?.ok === true;
  } catch {
    ok = false;
  }
  if (!ok) showToast(mountHost(), msg("toast_revealGone"));
}

function collect(src: string, target: Target) {
  const m: CollectMsg = {
    type: "glance:collect",
    items: [{ src }],
    target,
    group: newGroupId(),
    pageUrl: location.href,
    title: document.title,
  };
  void chrome.runtime.sendMessage(m).catch(() => undefined);
}

let batchRunning = false;

async function collectBatch(items: Candidate[], target: Target, tags: string[]): Promise<void> {
  const m: CollectMsg = {
    type: "glance:collect",
    items: items.map((i) => ({ src: i.src })),
    target,
    group: newGroupId(),
    pageUrl: location.href,
    title: document.title,
    tags,
  };
  batchRunning = true;
  try {
    await chrome.runtime.sendMessage(m);
  } catch {
    showToast(mountHost(), msg("err_disconnected"), undefined, "error");
  } finally {
    batchRunning = false;
  }
}

async function showCollectPage(pre?: Target) {
  if (batchRunning) {
    showToast(mountHost(), msg("dialog_busy"), undefined, "ok");
    return;
  }
  try {
    const s = await ask<StateReply>({ type: "glance:state" });
    if (!s?.hello || s.hello.libs.length === 0) {
      showToast(mountHost(), msg(s?.hello ? "menu_noLibrary" : "err_noHost"), undefined, "error");
      return;
    }
    const hello = s.hello;
    let targets = dialogTargets(s.recent, hello);
    if (pre && (pre.lib === null || hello.libs.some((l) => l.uid === pre.lib))) {
      targets = [pre, ...targets.filter((t) => !(t.lib === pre.lib && t.rel === pre.rel))].slice(0, 5);
    }
    openCollectDialog(mountHost(), findCandidates(document), {
      targets,
      tags: s.tags,
      label: (t) => targetLabel(t, hello, msg) || msg("picker_unknown"),
      onCollect: collectBatch,
    });
  } catch {
    /* 后台不在或页面已关 */
  }
}

// 补注入时已有一份活着的页面脚本：这一份什么也不做。
if (claimInstance(globalThis, undefined, isTop ? document : undefined)) {
  chrome.runtime.onMessage.addListener((m: FetchMsg | ToastMsg | PickMsg | CollectPageMsg | CountMsg | SelectRegionMsg | HideUiMsg | FullPrepareMsg | FullScrollMsg | FullRestoreMsg, _sender, sendResponse) => {
    switch (m?.type) {
      case "glance:fetch":
        void fetchHere(m.url).then(sendResponse);
        return true;
      case "glance:toast":
        if (isTop) {
          const kind = m.kind === "error" ? "error" : m.kind === "progress" ? "progress" : "ok";
          const token = m.reveal;
          const action = token ? { label: msg("toast_reveal"), run: () => void reveal(token) } : undefined;
          showToast(mountHost(), m.text, undefined, kind, { action, thumb: m.thumb });
        }
        sendResponse();
        return true;
      case "glance:collectPage":
        if (isTop) void showCollectPage(m.target);
        sendResponse();
        return true;
      case "glance:countImages":
        if (!isTop) return false;
        sendResponse({ count: findCandidates(document).items.length });
        return true;
      case "glance:selectRegion": {
        if (!isTop) return false;
        const hint = m.hint;
        void (async () => {
          let rect: RegionReply["rect"] = null;
          try {
            rect = await selectRegion(mountHost(), hint);
            if (rect) {
              // 选框已移除；再隐藏扩展界面并等两帧，免得选框进了截图
              setHostHidden(true);
              await new Promise<void>((r) => requestAnimationFrame(() => requestAnimationFrame(() => r())));
            }
          } finally {
            sendResponse({ rect, dpr: window.devicePixelRatio || 1 } satisfies RegionReply);
          }
        })();
        return true;
      }
      case "glance:hideUi":
        if (!isTop) return false;
        setHostHidden(m.hidden);
        if (m.hidden) void new Promise<void>((r) => requestAnimationFrame(() => requestAnimationFrame(() => r()))).then(() => sendResponse());
        else sendResponse();
        return true;
      case "glance:fullPrepare":
        if (!isTop) return false;
        sendResponse(prepareFull());
        return true;
      case "glance:fullScroll":
        if (!isTop) return false;
        void scrollFull(m.y, m.hide).then((y) => sendResponse({ y }));
        return true;
      case "glance:fullRestore":
        if (!isTop) return false;
        restoreFull();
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
            if (!s?.hello) {
              showToast(mountHost(), msg("err_noHost"), undefined, "error");
              return;
            }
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
    const dirs = async (lib: string, rel: string) => {
      const r = await ask<{ ok: boolean; dirs?: string[] }>({ type: "glance:dirs", lib, rel });
      return r?.ok && r.dirs ? r.dirs : [];
    };
    // 同一页面 10 秒内复用目录树；失败、无应答（后台参数不合法）都按 null
    const trees = new TreeCache(async (lib) => {
      const r = await ask<Reply<TreeList> | undefined>({ type: "glance:tree", lib });
      return r && r.ok ? { dirs: r.dirs, truncated: r.truncated } : null;
    });
    installDropPanel(
      document,
      mountHost, // 第一次需要界面时才挂宿主
      {
        state: async () => {
          const s = await ask<StateReply>({ type: "glance:state" });
          hello = s?.hello ?? null;
          return { hello, recent: s?.recent ?? [] };
        },
        tree: (lib) => trees.get(lib),
        label,
        pick: (h, lib) => openPicker(mountHost(), h, dirs, { lib }),
        enabled: getDragPanel,
      },
      collect,
      {
        // 协议 1 的旧 Glance：原来的右侧投放区
        legacy: () =>
          installDropZone(
            document,
            mountHost,
            async () => {
              const s = await ask<StateReply>({ type: "glance:state" });
              hello = s?.hello ?? null;
              if (!s?.hello || s.hello.libs.length === 0) return [];
              return [{ lib: null, rel: "" }, ...s.recent.slice(0, 2)];
            },
            collect,
            label,
            { manual: true }, // 显示时机由拖图面板决定（含设置开关与协议判断）
          ),
      },
    );
  }
}
