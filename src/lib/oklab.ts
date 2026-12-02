import type { PresetKey } from "../ipc/types";

/** `#RGB` 或 `#RRGGBB`（# 可省）→ [r, g, b]（0..255）；不合格为 null。 */
export function hexToRgb(hex: string): [number, number, number] | null {
  let h = hex.trim().replace(/^#/, "");
  if (/^[0-9a-fA-F]{3}$/.test(h)) h = [...h].map((c) => c + c).join("");
  if (!/^[0-9a-fA-F]{6}$/.test(h)) return null;
  const n = parseInt(h, 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

const byte = (v: number) => Math.min(255, Math.max(0, Math.round(v)));

/** [r, g, b]（各自夹到 0..255 并四舍五入）→ 大写 `#RRGGBB`。 */
export function rgbToHex(r: number, g: number, b: number): string {
  return "#" + [r, g, b].map((v) => byte(v).toString(16).padStart(2, "0")).join("").toUpperCase();
}

/** 色相 h（度，360 与 0 相同）、饱和度 s、明度 v（0..1）→ [r, g, b]（0..255）。 */
export function hsvToRgb(h: number, s: number, v: number): [number, number, number] {
  const hh = (((h % 360) + 360) % 360) / 60;
  const c = v * s;
  const x = c * (1 - Math.abs((hh % 2) - 1));
  const m = v - c;
  const [r, g, b] =
    hh < 1 ? [c, x, 0] : hh < 2 ? [x, c, 0] : hh < 3 ? [0, c, x] : hh < 4 ? [0, x, c] : hh < 5 ? [x, 0, c] : [c, 0, x];
  return [byte((r + m) * 255), byte((g + m) * 255), byte((b + m) * 255)];
}

/** 16 格预设的显示色（CSS background，只为界面；判定都在后端），顺序与草图一致。 */
export const PRESETS: { key: PresetKey; swatch: string }[] = [
  { key: "red", swatch: "#E5484D" },
  { key: "orange", swatch: "#F2994A" },
  { key: "yellow", swatch: "#F5D04A" },
  { key: "green", swatch: "#4CC38A" },
  { key: "cyan", swatch: "#2EC4D6" },
  { key: "blue", swatch: "#3E7BFA" },
  { key: "purple", swatch: "#8E5CF7" },
  { key: "rose", swatch: "#E0457B" },
  { key: "brown", swatch: "#8B5E3C" },
  { key: "beige", swatch: "#F3E3C7" },
  { key: "white", swatch: "#FFFFFF" },
  { key: "gray", swatch: "#9A9A9A" },
  { key: "black", swatch: "#111111" },
  { key: "lowSat", swatch: "linear-gradient(135deg,#bbb,#666)" },
  { key: "vivid", swatch: "conic-gradient(red,yellow,lime,cyan,blue,magenta,red)" },
  { key: "alpha", swatch: "repeating-conic-gradient(#888 0 25%,#ddd 0 50%) 0 0/12px 12px" },
];
