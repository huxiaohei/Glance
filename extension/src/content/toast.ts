export const TOAST_MS = 2000;
/** 进度提示留到被替换；兜底 120 秒（单张在途上限）。 */
export const PROGRESS_MS = 120_000;
const timers = new WeakMap<ShadowRoot, ReturnType<typeof setTimeout>>();

/** 左下角提示条；新的替换旧的，2 秒后移除。 */
export function showToast(root: ShadowRoot, text: string, detail?: string, kind: "ok" | "error" | "progress" = "ok") {
  const old = timers.get(root);
  if (old) clearTimeout(old);
  root.querySelector(".toast")?.remove();
  const el = document.createElement("div");
  el.className = `panel toast${kind === "error" ? " error" : ""}`;
  el.setAttribute("role", "status");
  const t = document.createElement("div");
  t.textContent = text;
  el.append(t);
  if (detail) {
    const d = document.createElement("div");
    d.className = "detail";
    d.textContent = detail;
    el.append(d);
  }
  root.append(el);
  timers.set(
    root,
    setTimeout(() => {
      el.remove();
      timers.delete(root);
    }, kind === "progress" ? PROGRESS_MS : TOAST_MS),
  );
}
