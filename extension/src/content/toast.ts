export const TOAST_MS = 2000;
/** 进度提示留到被替换；兜底 120 秒（单张在途上限）。 */
export const PROGRESS_MS = 120_000;
/** 带按钮的提示条停留 6 秒。 */
export const ACTION_MS = 6000;
export interface ToastAction {
  label: string;
  run: () => void;
}
const timers = new WeakMap<ShadowRoot, ReturnType<typeof setTimeout>>();

/** 左下角提示条；新的替换旧的，2 秒后移除。 */
export function showToast(
  root: ShadowRoot,
  text: string,
  detail?: string,
  kind: "ok" | "error" | "progress" = "ok",
  extra?: { action?: ToastAction; thumb?: string },
) {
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
  if (extra?.thumb) {
    const img = document.createElement("img");
    img.className = "thumb";
    img.alt = "";
    img.addEventListener("error", () => {
      img.hidden = true;
      el.classList.remove("has-thumb");
    });
    img.src = extra.thumb;
    el.classList.add("has-thumb");
    el.prepend(img);
  }
  const action = extra?.action;
  if (action) {
    const b = document.createElement("button");
    b.className = "primary";
    b.textContent = action.label;
    b.addEventListener("click", () => {
      if (b.disabled) return;
      b.disabled = true;
      action.run();
    });
    el.append(b);
  }
  root.append(el);
  timers.set(
    root,
    setTimeout(() => {
      el.remove();
      timers.delete(root);
    }, kind === "progress" ? PROGRESS_MS : action ? ACTION_MS : TOAST_MS),
  );
}
