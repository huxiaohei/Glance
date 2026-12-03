// 截图：可见区域、选区、整页（滚动分段拼接）。薄壳：浏览器行为在真实浏览器里验证。
import type {
  FullPrepareMsg,
  FullPrepareReply,
  FullRestoreMsg,
  FullScrollMsg,
  FullScrollReply,
  HideUiMsg,
  RegionReply,
  SelectRegionMsg,
} from "../shared/messages";
import { cropRect, planScroll, type Rect } from "../shared/stitch";
import { sendToTab } from "../shared/tabSend";

export const CAPTURE_GAP_MS = 500;
const RETRY_MS = 600;
const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

let lastCapture = 0;

export const isRateLimit = (e: unknown) => String((e as { message?: string })?.message ?? e).includes("MAX_CAPTURE_VISIBLE_TAB_CALLS_PER_SECOND");

/** `captureVisibleTab` 截的是窗口里当前激活的标签页：截前确认目标标签页仍在原窗口并处于激活状态，否则中止。 */
export async function ensureTab(tabId: number, windowId: number): Promise<void> {
  const tab = await chrome.tabs.get(tabId);
  if (tab.active !== true || tab.windowId !== windowId) throw new Error("tabChanged");
}

/** 两次间隔不少于 500 ms；仅在被限流时 600 ms 后重试一次。 */
async function snap(tabId: number, windowId: number): Promise<ImageBitmap> {
  const wait = lastCapture + CAPTURE_GAP_MS - Date.now();
  if (wait > 0) await sleep(wait);
  await ensureTab(tabId, windowId);
  const shoot = async () => {
    lastCapture = Date.now();
    return chrome.tabs.captureVisibleTab(windowId, { format: "png" });
  };
  let url: string;
  try {
    url = await shoot();
  } catch (e) {
    if (!isRateLimit(e)) throw e;
    await sleep(RETRY_MS);
    await ensureTab(tabId, windowId);
    url = await shoot();
  }
  return createImageBitmap(await (await fetch(url)).blob());
}

async function windowOf(tabId: number): Promise<number> {
  const tab = await chrome.tabs.get(tabId);
  if (tab.windowId === undefined) throw new Error("noWindow");
  return tab.windowId;
}

const toBytes = async (c: OffscreenCanvas) => new Uint8Array(await (await c.convertToBlob({ type: "image/png" })).arrayBuffer());

const send = <T>(tabId: number, m: unknown): Promise<T> => sendToTab<T>(tabId, m, 0);
const hideUi = (tabId: number, hidden: boolean) => send<void>(tabId, { type: "glance:hideUi", hidden } satisfies HideUiMsg).catch(() => undefined);

/** 可见区域。先隐藏扩展自己的界面，截完恢复。 */
export async function captureVisible(tabId: number): Promise<Uint8Array> {
  const windowId = await windowOf(tabId);
  await hideUi(tabId, true);
  try {
    const bmp = await snap(tabId, windowId);
    try {
      const c = new OffscreenCanvas(bmp.width, bmp.height);
      c.getContext("2d")!.drawImage(bmp, 0, 0);
      return await toBytes(c);
    } finally {
      bmp.close();
    }
  } finally {
    await hideUi(tabId, false);
  }
}

/** 让用户在页面上拖框选区；取消返回 `null`。回来时选框已移除、扩展界面已隐藏、画面已重绘。 */
export async function selectRegionIn(tabId: number, hint: string): Promise<RegionReply | null> {
  const r = await send<RegionReply>(tabId, { type: "glance:selectRegion", hint } satisfies SelectRegionMsg);
  return r?.rect ? r : null;
}

/** 选区：截下可见区域再按设备像素裁剪。调用方负责之后恢复界面（`restoreUi`）。 */
export async function captureRegion(tabId: number, rect: Rect, dpr = 1): Promise<Uint8Array> {
  const windowId = await windowOf(tabId);
  try {
    const bmp = await snap(tabId, windowId);
    try {
      const r = cropRect(rect, dpr);
      const x = Math.min(Math.max(0, r.x), bmp.width - 1);
      const y = Math.min(Math.max(0, r.y), bmp.height - 1);
      const w = Math.max(1, Math.min(r.w, bmp.width - x));
      const h = Math.max(1, Math.min(r.h, bmp.height - y));
      const c = new OffscreenCanvas(w, h);
      c.getContext("2d")!.drawImage(bmp, x, y, w, h, 0, 0, w, h);
      return await toBytes(c);
    } finally {
      bmp.close();
    }
  } finally {
    await hideUi(tabId, false);
  }
}

/** 整页：按 `planScroll` 逐段滚动截图，在 `OffscreenCanvas` 上拼接。无论成败都还原页面。 */
export async function captureFullPage(tabId: number): Promise<{ bytes: Uint8Array; truncated: boolean }> {
  const windowId = await windowOf(tabId);
  const info = await send<FullPrepareReply>(tabId, { type: "glance:fullPrepare" } satisfies FullPrepareMsg);
  const plan = planScroll(info.pageH, info.viewH, info.dpr);
  await hideUi(tabId, true);
  try {
    let c: OffscreenCanvas | null = null;
    let ctx: OffscreenCanvasRenderingContext2D | null = null;
    for (const [i, off] of plan.offsets.entries()) {
      const r = await send<FullScrollReply>(tabId, { type: "glance:fullScroll", y: off, hide: i > 0 } satisfies FullScrollMsg);
      const bmp = await snap(tabId, windowId);
      try {
        if (!c) {
          c = new OffscreenCanvas(bmp.width, plan.outHeight);
          ctx = c.getContext("2d")!;
        }
        ctx!.drawImage(bmp, 0, Math.round((r?.y ?? off) * info.dpr)); // 立即画上，不攒着
      } finally {
        bmp.close();
      }
    }
    return { bytes: await toBytes(c!), truncated: plan.truncated };
  } finally {
    // 页面一侧的 try/finally 之外再兜一层：后台主动发还原
    await send<void>(tabId, { type: "glance:fullRestore" } satisfies FullRestoreMsg).catch(() => undefined);
    await hideUi(tabId, false);
  }
}
