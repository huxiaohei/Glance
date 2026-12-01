import type { TagInfo } from "../ipc/types";

/** 单个标签的最长字数（与后端 MAX_TAG_CHARS 一致）。 */
export const MAX_TAG_CHARS = 64;

/** 比较键：全角折成半角（含全角空格）、再转小写。与后端 library::model::tag_key 相同。 */
export function tagKey(tag: string): string {
  let out = "";
  for (const ch of tag) {
    const c = ch.codePointAt(0)!;
    if (c === 0x3000) out += " ";
    else if (c >= 0xff01 && c <= 0xff5e) out += String.fromCodePoint(c - 0xfee0);
    else out += ch;
  }
  return out.toLowerCase();
}

/** 规范化：按 / 分段、各段去首尾空白、去掉空段再用 / 连起来；空或超过 64 字为 null。与后端 normalize_tag 相同。 */
export function normalizeTag(raw: string): string | null {
  const joined = raw
    .split("/")
    .map((s) => s.trim())
    .filter((s) => s !== "")
    .join("/");
  const n = [...joined].length;
  return n > 0 && n <= MAX_TAG_CHARS ? joined : null;
}

/**
 * 输入时的下拉提示：前缀匹配在前、包含匹配在后，各自按使用次数降序，合计最多 limit 条；exclude 里的（按键比较）不出现。
 * 规范化后的输入不与任何已有标签、也不与 exclude 同键时，末尾加 { name: 输入, isNew: true }。
 */
export function suggestTags(
  input: string,
  all: TagInfo[],
  exclude: string[],
  limit = 8,
): { name: string; isNew: boolean }[] {
  const norm = normalizeTag(input);
  const q = tagKey(norm ?? input.trim());
  if (q === "") return [];
  const excluded = new Set(exclude.map(tagKey));
  const prefix: TagInfo[] = [];
  const contains: TagInfo[] = [];
  for (const tag of all) {
    const k = tagKey(tag.name);
    if (excluded.has(k)) continue;
    if (k.startsWith(q)) prefix.push(tag);
    else if (k.includes(q)) contains.push(tag);
  }
  const byCount = (a: TagInfo, b: TagInfo) => b.count - a.count;
  const out = [...prefix.sort(byCount), ...contains.sort(byCount)]
    .slice(0, limit)
    .map((tag) => ({ name: tag.name, isNew: false }));
  if (norm !== null) {
    const k = tagKey(norm);
    if (!excluded.has(k) && !all.some((tag) => tagKey(tag.name) === k)) out.push({ name: norm, isNew: true });
  }
  return out;
}
