// 整页截图在页面一侧的动作：量尺寸、逐段滚动、临时隐藏 fixed / sticky 元素、结束还原。

interface Saved {
  x: number;
  y: number;
  hidden: { el: HTMLElement; value: string; priority: string }[];
  hiddenDone: boolean;
}
let saved: Saved | null = null;
export const SAFETY_MS = 5000;
let safety: ReturnType<typeof setTimeout> | null = null;
/** 后台没有再发滚动或还原（崩了、标签页被切走）时，自己还原。 */
const arm = () => {
  if (safety) clearTimeout(safety);
  safety = setTimeout(restoreFull, SAFETY_MS);
};

const instant = (x: number, y: number) => window.scrollTo({ left: x, top: y, behavior: "instant" as ScrollBehavior });
const frame = () => new Promise<void>((r) => requestAnimationFrame(() => r()));
const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

export function prepareFull(): { pageH: number; viewH: number; dpr: number } {
  saved ??= { x: window.scrollX, y: window.scrollY, hidden: [], hiddenDone: false };
  arm();
  const de = document.documentElement;
  const pageH = Math.max(de.scrollHeight, document.body?.scrollHeight ?? 0);
  return { pageH, viewH: document.documentElement.clientHeight, dpr: window.devicePixelRatio || 1 };
}

function hideFixed() {
  if (!saved || saved.hiddenDone) return;
  saved.hiddenDone = true;
  for (const el of document.querySelectorAll<HTMLElement>("*")) {
    const pos = getComputedStyle(el).position;
    if (pos !== "fixed" && pos !== "sticky") continue;
    saved.hidden.push({ el, value: el.style.getPropertyValue("visibility"), priority: el.style.getPropertyPriority("visibility") });
    el.style.setProperty("visibility", "hidden", "important");
  }
}

/** 滚到 `y`（`hide` 为真时先隐藏 fixed / sticky），等画面稳定，返回实际滚动位置。 */
export async function scrollFull(y: number, hide: boolean): Promise<number> {
  if (!saved) prepareFull();
  arm();
  if (hide) hideFixed();
  instant(window.scrollX, y);
  await frame();
  await frame();
  await sleep(120); // 给懒加载与滚动动画一点时间
  return window.scrollY;
}

/** 还原隐藏的元素与滚动位置；重复调用无害。 */
export function restoreFull(): void {
  if (safety) clearTimeout(safety);
  safety = null;
  const s = saved;
  saved = null;
  if (!s) return;
  for (const h of s.hidden) {
    if (h.value) h.el.style.setProperty("visibility", h.value, h.priority);
    else h.el.style.removeProperty("visibility");
  }
  instant(s.x, s.y);
}
