export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export const MAX_OUT_HEIGHT = 20000;

/**
 * 整页截图的滚动计划。`offsets` 是 CSS 像素的滚动位置，最后一段对齐页底；
 * `outHeight` 是设备像素的输出高度，不超过 `maxOut`（超过则 `truncated`）。
 */
export function planScroll(
  pageH: number,
  viewH: number,
  dpr: number,
  maxOut = MAX_OUT_HEIGHT,
): { offsets: number[]; outHeight: number; truncated: boolean } {
  const full = Math.round(pageH * dpr);
  const truncated = full > maxOut;
  const outHeight = Math.max(1, Math.min(full, maxOut));
  const cssTotal = outHeight / dpr;
  const offsets: number[] = [];
  if (viewH > 0) {
    for (let y = 0; y + viewH < cssTotal; y += viewH) offsets.push(y);
  }
  offsets.push(Math.max(0, cssTotal - viewH));
  return { offsets, outHeight, truncated };
}

/** 选区（CSS 像素）换成截图上的设备像素。 */
export function cropRect(rect: Rect, dpr: number): Rect {
  return { x: Math.round(rect.x * dpr), y: Math.round(rect.y * dpr), w: Math.round(rect.w * dpr), h: Math.round(rect.h * dpr) };
}

/** 本地时间 `YYYYMMDD_HHMMSS`，供截图文件名。 */
export function shotStamp(d: Date): string {
  const p = (n: number, w = 2) => String(n).padStart(w, "0");
  return `${p(d.getFullYear(), 4)}${p(d.getMonth() + 1)}${p(d.getDate())}_${p(d.getHours())}${p(d.getMinutes())}${p(d.getSeconds())}`;
}
