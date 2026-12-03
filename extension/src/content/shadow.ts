import { CSS } from "./theme";
import { HOST_ATTR } from "./instance";

/** 页面上唯一的宿主元素；界面全在封闭的 Shadow DOM 里。重复调用返回同一个。 */
let root: ShadowRoot | null = null;
let hostEl: HTMLElement | null = null;

/** 截图时隐藏 / 恢复宿主（没挂过就什么也不做）。 */
export function setHostHidden(hidden: boolean) {
  if (hostEl) hostEl.style.visibility = hidden ? "hidden" : "";
}

export function mountHost(): ShadowRoot {
  if (root) return root;
  const host = document.createElement("div");
  host.setAttribute(
    "style",
    "all: initial; position: fixed; inset: 0; z-index: 2147483647; pointer-events: none;",
  );
  host.setAttribute(HOST_ATTR, "");
  hostEl = host;
  root = host.attachShadow({ mode: "closed" });
  const style = document.createElement("style");
  style.textContent = CSS;
  root.append(style);
  (document.documentElement ?? document.body).append(host);
  return root;
}
