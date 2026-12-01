// 页面上所有扩展界面共用的固定深色样式（不跟随网页，也不受网页样式影响）。
export const PANEL = "#2E2E2E";
export const ACCENT = "#4C9AFF";
export const TEXT = "#E8E8E8";
export const MUTED = "#9A9A9A";
export const LINE = "#454545";
export const ERROR = "#FF6B6B";
export const RADIUS = "10px";
export const PAD = "14px";

export const CSS = `
:host { all: initial; }
* { box-sizing: border-box; font-family: -apple-system, "Segoe UI", system-ui, sans-serif; font-size: 13px; color: ${TEXT}; }
.panel { background: ${PANEL}; border-radius: ${RADIUS}; padding: ${PAD}; border: 1px solid ${LINE}; box-shadow: 0 8px 30px rgba(0,0,0,.45); pointer-events: auto; }
button { background: transparent; border: 1px solid ${LINE}; border-radius: 6px; padding: 6px 10px; cursor: pointer; text-align: left; }
button:hover:not(:disabled) { border-color: ${ACCENT}; }
button:disabled { opacity: .45; cursor: default; }
button.primary { background: ${ACCENT}; border-color: ${ACCENT}; color: #fff; }
.toast { position: fixed; left: 20px; bottom: 20px; max-width: 420px; display: flex; flex-direction: column; gap: 2px; }
.toast.error { border-color: ${ERROR}; }
.toast .detail { color: ${MUTED}; word-break: break-all; }
.zone { position: fixed; right: 0; top: 50%; transform: translateY(-50%); width: 180px; border-radius: ${RADIUS} 0 0 ${RADIUS}; display: flex; flex-direction: column; gap: 8px; animation: slide .15s ease-out; }
@keyframes slide { from { transform: translate(100%, -50%); } to { transform: translate(0, -50%); } }
.zone .item { border-style: dashed; padding: 14px 10px; word-break: break-all; }
.zone .item.over { border-color: ${ACCENT}; background: rgba(76,154,255,.18); }
.backdrop { position: fixed; inset: 0; background: rgba(0,0,0,.35); display: flex; align-items: center; justify-content: center; pointer-events: auto; }
.picker { width: 340px; max-height: 70vh; display: flex; flex-direction: column; gap: 8px; }
.picker .list { overflow: auto; display: flex; flex-direction: column; gap: 4px; }
.picker .path { color: ${MUTED}; }
.picker .empty { color: ${MUTED}; padding: 6px 0; }
.picker .foot { display: flex; gap: 8px; justify-content: flex-end; border-top: 1px solid ${LINE}; padding-top: 8px; }
`;
