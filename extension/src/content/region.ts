import type { Rect } from "../shared/stitch";

export const MIN_REGION = 4;
export const REGION_TIMEOUT_MS = 60_000;

/** 页面上拖框选区（CSS 像素，相对视口）。Esc 取消；宽或高小于 4 视为取消。结束时先移除选区框再返回。 */
export function selectRegion(root: ShadowRoot, hint = ""): Promise<Rect | null> {
  return new Promise((resolve) => {
    const overlay = document.createElement("div");
    overlay.className = "region";
    const box = document.createElement("div");
    box.className = "region-box";
    box.hidden = true;
    overlay.append(box);
    if (hint) {
      const h = document.createElement("div");
      h.className = "panel region-hint";
      h.textContent = hint;
      overlay.append(h);
    }
    root.append(overlay);

    let start: { x: number; y: number } | null = null;
    let done = false;
    const rectTo = (x: number, y: number): Rect => {
      const s = start!;
      return { x: Math.min(s.x, x), y: Math.min(s.y, y), w: Math.abs(x - s.x), h: Math.abs(y - s.y) };
    };
    const timer = setTimeout(() => finish(null), REGION_TIMEOUT_MS);
    const onHidden = () => {
      if (document.visibilityState === "hidden") finish(null);
    };
    const onCancel = () => finish(null);
    const finish = (r: Rect | null) => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      document.removeEventListener("visibilitychange", onHidden);
      document.removeEventListener("pointercancel", onCancel, true);
      window.removeEventListener("blur", onCancel);
      document.removeEventListener("keydown", onKey, true);
      document.removeEventListener("mousemove", onMove, true);
      document.removeEventListener("mouseup", onUp, true);
      overlay.remove();
      resolve(r && r.w >= MIN_REGION && r.h >= MIN_REGION ? r : null);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        finish(null);
      }
    };
    const onMove = (e: MouseEvent) => {
      if (!start) return;
      const r = rectTo(e.clientX, e.clientY);
      box.hidden = false;
      box.style.cssText = `left:${r.x}px;top:${r.y}px;width:${r.w}px;height:${r.h}px`;
    };
    const onUp = (e: MouseEvent) => {
      if (start) finish(rectTo(e.clientX, e.clientY));
    };
    overlay.addEventListener("mousedown", (e) => {
      if (e.button !== 0) return;
      e.preventDefault();
      start = { x: e.clientX, y: e.clientY };
    });
    document.addEventListener("visibilitychange", onHidden);
    document.addEventListener("pointercancel", onCancel, true);
    window.addEventListener("blur", onCancel);
    document.addEventListener("keydown", onKey, true);
    document.addEventListener("mousemove", onMove, true);
    document.addEventListener("mouseup", onUp, true);
  });
}
