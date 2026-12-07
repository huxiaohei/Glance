// 选项页：扩展版本、隐私说明与“本扩展不联网”，加一个设置项“拖图时显示收图面板”。
import { getDragPanel, setDragPanel } from "../shared/storage";

const msg = (k: string, s?: string | string[]) => chrome.i18n.getMessage(k, s);

export async function renderOptions(root: HTMLElement): Promise<void> {
  document.title = msg("options_title");
  const wrap = document.createElement("main");
  wrap.style.cssText = "max-width:560px;margin:40px auto;padding:0 16px;font:14px/1.6 -apple-system,'Segoe UI',system-ui,sans-serif;color:#E8E8E8";
  document.body.style.cssText = "background:#2E2E2E;margin:0";
  const h = document.createElement("h1");
  h.textContent = msg("options_title");
  h.style.cssText = "font-size:20px;margin:0 0 8px";
  const v = document.createElement("p");
  v.dataset.field = "version";
  v.textContent = msg("options_version", chrome.runtime.getManifest().version);
  const p = document.createElement("p");
  p.dataset.field = "privacy";
  p.textContent = msg("options_privacy");
  const o = document.createElement("p");
  o.dataset.field = "offline";
  o.textContent = msg("options_offline");
  const label = document.createElement("label");
  label.style.cssText = "display:flex;align-items:center;gap:8px;margin:16px 0;cursor:pointer";
  const box = document.createElement("input");
  box.type = "checkbox";
  box.dataset.field = "dragPanel";
  box.style.cssText = "width:16px;height:16px;margin:0;accent-color:#4C8BF5";
  box.checked = await getDragPanel().catch(() => true);
  box.addEventListener("change", () => {
    const want = box.checked;
    setDragPanel(want).catch(() => {
      box.checked = !want;
    });
  });
  label.append(box, document.createTextNode(msg("options_dragPanel")));
  wrap.append(h, v, label, p, o);
  root.replaceChildren(wrap);
}

const rootEl = typeof document === "undefined" ? null : document.getElementById("root");
if (rootEl) void renderOptions(rootEl);
