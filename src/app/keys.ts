export interface KeyLike {
  key: string;
  metaKey: boolean;
  ctrlKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
  /** 物理键位（如 "Digit1"）。Shift+数字靠它匹配，因为此时 key 是 "!" 之类。 */
  code?: string;
}

export function detectMac(
  nav: { platform?: string; userAgent?: string } | undefined = typeof navigator === "undefined" ? undefined : navigator,
): boolean {
  if (!nav) return false;
  // platform 可能是空串（已弃用的属性），这时退回 userAgent
  return /mac|iphone|ipad/i.test(nav.platform || nav.userAgent || "");
}

export const IS_MAC: boolean = detectMac();

function parse(combo: string): { mod: boolean; shift: boolean; alt: boolean; key: string } {
  const parts = combo.split("+");
  // 末尾为空说明按键本身是 "+"（如 "Mod++"）
  const key = parts[parts.length - 1] === "" ? "+" : parts[parts.length - 1];
  const mods = new Set(parts.slice(0, -1));
  return { mod: mods.has("Mod"), shift: mods.has("Shift"), alt: mods.has("Alt"), key };
}

/** 组合键写法："Mod+A"、"Shift+ArrowLeft"、"F5"、"?"、"Tab"，以及单按的 "Shift"（按住型命令用）。Mod 在 macOS 上是 Cmd，其他平台是 Ctrl。
 *  字母不分大小写。单个非字母数字的可打印字符（如 "?"）按打出的字符匹配，不比较 Shift
 *  （带 Shift 才能打出的符号照打出的字符写，如 "?"，不写 "Shift+/"）。
 *  数字键例外：写了 Shift 的数字（如 "Shift+1"）按 e.code === "Digit1" 且 Shift 按下匹配，
 *  因为此时 e.key 是 "!"、"@" 之类，不能比；不带 Shift 的数字在 Shift 按下时不匹配。其余修饰键必须完全一致。 */
export function matchKey(e: KeyLike, combo: string, isMac: boolean): boolean {
  const c = parse(combo);
  const modDown = isMac ? e.metaKey : e.ctrlKey;
  const otherDown = isMac ? e.ctrlKey : e.metaKey;
  if (c.mod !== modDown || otherDown) return false;
  if (c.alt !== e.altKey) return false;
  // 单独的修饰键（"Shift"）：此时 e.shiftKey 恒为真，只比键名
  if (c.key === "Shift") return e.key === "Shift";
  if (c.shift && /^[0-9]$/.test(c.key)) return e.shiftKey && e.code === `Digit${c.key}`;
  const printableSymbol = c.key.length === 1 && !/[a-z0-9]/i.test(c.key);
  if (!printableSymbol && c.shift !== e.shiftKey) return false;
  return c.key.length === 1 ? e.key.toLowerCase() === c.key.toLowerCase() : e.key === c.key;
}

const ARROWS: Record<string, string> = { ArrowLeft: "←", ArrowRight: "→", ArrowUp: "↑", ArrowDown: "↓" };

/** 显示用的键名：方向键与退格各平台都用符号；向前删除在 macOS 上是 ⌦，其他平台 Del。 */
function keyLabel(key: string, isMac: boolean): string {
  if (key === " ") return "Space";
  if (key === "Shift") return isMac ? "⇧" : "Shift";
  if (key === "Backspace") return "⌫";
  if (key === "Delete") return isMac ? "⌦" : "Del";
  return ARROWS[key] ?? (key.length === 1 ? key.toUpperCase() : key);
}

/** 显示用：macOS "⌘A" "⇧←" "F5" "⌘⌫"；其他平台 "Ctrl+A" "Shift+←" "Del"。 */
export function formatKey(combo: string, isMac: boolean): string {
  const c = parse(combo);
  const key = keyLabel(c.key, isMac);
  if (isMac) return `${c.alt ? "⌥" : ""}${c.shift ? "⇧" : ""}${c.mod ? "⌘" : ""}${key}`;
  return [c.mod ? "Ctrl" : "", c.alt ? "Alt" : "", c.shift ? "Shift" : "", key].filter(Boolean).join("+");
}
