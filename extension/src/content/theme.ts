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
.toast button { align-self: flex-start; margin-top: 6px; }
.toast.has-thumb { display: grid; grid-template-columns: 28px 1fr; column-gap: 10px; align-items: center; }
.toast.has-thumb > :not(.thumb) { grid-column: 2; }
.toast .thumb { grid-column: 1; grid-row: 1 / span 3; width: 28px; height: 28px; object-fit: cover; border-radius: 4px; }
.toast .thumb[hidden] { display: none; }
.toast.error { border-color: ${ERROR}; }
.toast .detail { color: ${MUTED}; word-break: break-all; }
.region { position: fixed; inset: 0; cursor: crosshair; background: rgba(0,0,0,.25); pointer-events: auto; }
.region-box { position: fixed; border: 1.5px solid ${ACCENT}; background: rgba(76,154,255,.12); pointer-events: none; }
.region-hint { position: fixed; left: 50%; top: 20px; transform: translateX(-50%); }
.zone { position: fixed; right: 0; top: 50%; transform: translateY(-50%); width: 180px; border-radius: ${RADIUS} 0 0 ${RADIUS}; display: flex; flex-direction: column; gap: 8px; animation: slide .15s ease-out; }
@keyframes slide { from { transform: translate(100%, -50%); } to { transform: translate(0, -50%); } }
.zone .item { border-style: dashed; padding: 14px 10px; word-break: break-all; }
.zone .item.over { border-color: ${ACCENT}; background: rgba(76,154,255,.18); }
.drop-panel { position: fixed; top: 24px; left: 50%; transform: translateX(-50%); width: min(560px, calc(100vw - 32px)); height: 300px; display: flex; gap: 12px; animation: drop-in .12s ease-out; }
@keyframes drop-in { from { opacity: 0; transform: translate(-50%, -8px); } to { opacity: 1; transform: translate(-50%, 0); } }
.drop-panel .inbox { flex: none; width: 180px; display: flex; align-items: center; justify-content: center; text-align: center; white-space: pre-line; word-break: break-all; padding: 10px; border: 1px dashed ${LINE}; border-radius: 8px; }
.drop-panel .inbox.over { border-color: ${ACCENT}; background: rgba(76,154,255,.18); }
.drop-panel .inbox[aria-disabled="true"] { opacity: .45; color: ${MUTED}; }
.drop-panel .right { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 6px; }
.drop-panel .tabs { display: flex; gap: 6px; overflow: hidden; flex: none; }
.drop-panel .tab { padding: 3px 10px; white-space: nowrap; }
.drop-panel .tab[aria-selected="true"] { border-color: ${ACCENT}; }
.drop-panel .tab.over { background: rgba(76,154,255,.18); }
.drop-panel .list { flex: 1; min-height: 0; overflow: auto; }
.drop-panel .heading { color: ${MUTED}; font-size: 12px; padding: 6px 8px 2px; }
.drop-panel .row { padding: 4px 8px; border-radius: 6px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.drop-panel .row.over { background: rgba(76,154,255,.25); }
.drop-panel .mark { display: inline-block; width: 14px; color: ${MUTED}; }
.drop-panel .truncated { color: ${MUTED}; padding: 6px 8px; }
.drop-panel .more { flex: none; border-style: dashed; }
.drop-panel .more.over { border-color: ${ACCENT}; background: rgba(76,154,255,.18); }
.backdrop { position: fixed; inset: 0; background: rgba(0,0,0,.35); display: flex; align-items: center; justify-content: center; pointer-events: auto; }
.picker { width: 340px; max-height: 70vh; display: flex; flex-direction: column; gap: 8px; }
.picker .list { overflow: auto; display: flex; flex-direction: column; gap: 4px; }
.picker .path { color: ${MUTED}; }
.picker .empty { color: ${MUTED}; padding: 6px 0; }
.picker .newdir { display: flex; flex-direction: column; gap: 4px; }
.picker .newdir input { background: transparent; color: ${TEXT}; font: inherit; border: 1px solid ${LINE}; border-radius: 6px; padding: 6px 10px; outline: none; }
.picker .newdir input:focus { border-color: ${ACCENT}; }
.picker .newdir input[aria-invalid="true"] { border-color: ${ERROR}; }
.picker .newdir .bad { color: ${ERROR}; font-size: 12px; }
.picker .foot { display: flex; gap: 8px; justify-content: flex-end; border-top: 1px solid ${LINE}; padding-top: 8px; }
.collect { width: min(880px, 92vw); height: min(540px, 86vh); display: flex; flex-direction: column; padding: 0; }
.collect .c-head, .collect .c-foot { display: flex; align-items: center; gap: 10px; padding: 12px 16px; }
.collect .c-head { border-bottom: 1px solid ${LINE}; }
.collect .c-foot { border-top: 1px solid ${LINE}; }
.collect .spacer { flex: 1; }
.collect .c-sub { color: ${MUTED}; font-size: 12px; }
.collect [aria-pressed="true"][data-action=sort] { border-color: ${ACCENT}; }
.collect .c-grid { flex: 1; overflow: auto; display: grid; grid-template-columns: repeat(auto-fill, minmax(120px, 1fr)); gap: 12px; padding: 16px; align-content: start; }
.collect .c-card { position: relative; aspect-ratio: 4 / 5; padding: 0; border: 0; border-radius: 6px; overflow: hidden; background: #232323; opacity: .55; }
.collect .c-card img { width: 100%; height: 100%; object-fit: cover; display: block; }
.collect .c-card[aria-pressed="true"] { opacity: 1; outline: 2px solid ${ACCENT}; outline-offset: 2px; }
.collect .c-size { position: absolute; left: 6px; bottom: 6px; font-size: 10px; color: #fff; background: rgba(0,0,0,.45); padding: 0 5px; border-radius: 4px; }
.collect .c-tick { position: absolute; right: 6px; top: 6px; width: 18px; height: 18px; border-radius: 50%; border: 1.5px solid rgba(255,255,255,.8); }
.collect .c-card[aria-pressed="true"] .c-tick { background: ${ACCENT}; border-color: ${ACCENT}; }
.collect .c-card[aria-pressed="true"] .c-tick::after { content: "\\2713"; color: #fff; font-size: 11px; position: absolute; inset: 0; display: flex; align-items: center; justify-content: center; }
.collect .c-target { background: #232323; border: 1px solid #444; border-radius: 6px; padding: 5px 8px; width: 200px; }
.collect .c-tags { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; }
.collect .c-chip { display: inline-flex; align-items: center; gap: 4px; background: rgba(76,154,255,.18); border-radius: 10px; padding: 2px 4px 2px 8px; }
.collect .c-x { border: 0; padding: 0 4px; color: ${MUTED}; }
.collect .c-taginput { background: transparent; border: 1px solid ${LINE}; border-radius: 6px; padding: 4px 8px; width: 110px; }
`;
