export const TOAST_MS = 2000;
const timers = new WeakMap<ShadowRoot, ReturnType<typeof setTimeout>>();

/** 左下角提示条；新的替换旧的，2 秒后移除。 */
export function showToast(root: ShadowRoot, text: string, detail?: string, kind: "ok" | "error" = "ok") {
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
    }, TOAST_MS),
  );
}
