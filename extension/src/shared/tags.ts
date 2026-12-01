export const MAX_TAGS = 50;
export const MAX_TAG_CHARS = 64;

/** 去空白、去空、去重、每个按字符（码点）截到 64、最多 50 个；主机侧另有一遍清洗，这里不让垃圾发出去。 */
export function sanitizeTags(tags: unknown[]): string[] {
  const out: string[] = [];
  for (const t of tags) {
    if (typeof t !== "string") continue;
    const v = Array.from(t.trim()).slice(0, MAX_TAG_CHARS).join("").trim();
    if (v && !out.includes(v)) out.push(v);
    if (out.length >= MAX_TAGS) break;
  }
  return out;
}
