import type { Target } from "../shared/targets";

const IMG_URL = /\.(png|jpe?g|gif|webp|avif|bmp|svg)(\?|#|$)/i;

/** 拖动的是不是图片：`<img>`（含 `<picture>` 里的）、或拖拽数据里有图片网址。 */
export function imageSrc(e: DragEvent): string | null {
  const t = e.target;
  if (t instanceof Element) {
    const img = t instanceof HTMLImageElement ? t : t.closest("picture")?.querySelector("img") ?? null;
    if (img) return img.currentSrc || img.src || null;
  }
  try {
    const u = e.dataTransfer?.getData("text/uri-list")?.split("\n").find((l) => l && !l.startsWith("#"));
    if (u && IMG_URL.test(u)) return u.trim();
  } catch {
    /* 拖动开始后部分浏览器不允许读 */
  }
  return null;
}

export interface Labeler {
  (t: Target): string;
}

/**
 * 拖图片时右侧滑出投放区；松在某项上调用 `onDrop`。`dragend`、Esc、指针离开窗口时收起，不调用。
 * 返回卸载函数。
 */
export function installDropZone(
  doc: Document,
  root: ShadowRoot | (() => ShadowRoot),
  getTargets: () => Promise<Target[]>,
  onDrop: (src: string, t: Target) => void,
  label: Labeler = (t) => (t.lib === null ? "Inbox" : `${t.lib}${t.rel ? " / " + t.rel : ""}`),
  /** 只给测试：jsdom 里派发的事件都不可信。正式代码不传。 */
  opts: { allowUntrusted?: boolean; manual?: boolean } = {},
): (() => void) & { show(src: string): void } {
  let zone: HTMLElement | null = null;
  let seq = 0;

  const hide = () => {
    seq++;
    zone?.remove();
    zone = null;
  };

  const show = async (src: string) => {
    const my = ++seq;
    let targets: Target[];
    try {
      targets = await getTargets();
    } catch {
      return;
    }
    if (my !== seq || targets.length === 0) return; // 期间已收起
    zone?.remove();
    const el = doc.createElement("div");
    el.className = "panel zone";
    targets.forEach((t, i) => {
      const b = doc.createElement("button");
      b.className = "item";
      b.dataset.target = String(i);
      b.textContent = label(t);
      b.addEventListener("dragover", (e) => {
        e.preventDefault();
        b.classList.add("over");
      });
      b.addEventListener("dragleave", () => b.classList.remove("over"));
      b.addEventListener("drop", (e) => {
        e.preventDefault();
        e.stopPropagation();
        hide();
        onDrop(src, t);
      });
      el.append(b);
    });
    (typeof root === "function" ? root() : root).append(el);
    zone = el;
  };

  const onStart = (e: Event) => {
    if (!e.isTrusted && !opts.allowUntrusted) return; // 页面脚本能伪造 dragstart，只认用户真实的拖动
    const src = imageSrc(e as DragEvent);
    if (src) void show(src);
  };
  const onLeave = (e: Event) => {
    const d = e as DragEvent;
    if (d.relatedTarget) return;
    const w = doc.defaultView;
    const out = !w || d.clientX <= 0 || d.clientY <= 0 || d.clientX >= w.innerWidth || d.clientY >= w.innerHeight;
    if (out) hide();
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Escape" && zone) hide();
  };

  // manual：不自己听 dragstart，由调用方（拖图面板）在判断完后用 show 手动显示
  if (!opts.manual) doc.addEventListener("dragstart", onStart, true);
  doc.addEventListener("dragend", hide, true);
  doc.addEventListener("drop", hide); // 拖动源被页面移除时收不到 dragend
  doc.addEventListener("dragleave", onLeave, true);
  doc.addEventListener("keydown", onKey, true);
  const off = () => {
    hide();
    doc.removeEventListener("dragstart", onStart, true);
    doc.removeEventListener("dragend", hide, true);
    doc.removeEventListener("drop", hide);
    doc.removeEventListener("dragleave", onLeave, true);
    doc.removeEventListener("keydown", onKey, true);
  };
  return Object.assign(off, { show: (src: string) => void show(src) });
}
