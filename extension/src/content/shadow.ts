import { CSS } from "./theme";

/** 页面上唯一的宿主元素；界面全在封闭的 Shadow DOM 里。重复调用返回同一个。 */
let root: ShadowRoot | null = null;
export function mountHost(): ShadowRoot {
  if (root) return root;
  const host = document.createElement("div");
  host.setAttribute(
    "style",
    "all: initial; position: fixed; inset: 0; z-index: 2147483647; pointer-events: none;",
  );
  root = host.attachShadow({ mode: "closed" });
  const style = document.createElement("style");
  style.textContent = CSS;
  root.append(style);
  (document.documentElement ?? document.body).append(host);
  return root;
}
