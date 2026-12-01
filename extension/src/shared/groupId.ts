/** 一批收图共用的编号。`crypto.randomUUID` 在 http 页面（非安全上下文）里没有，退回 `getRandomValues`。 */
export function newGroupId(): string {
  const c = globalThis.crypto;
  if (typeof c?.randomUUID === "function") return c.randomUUID();
  const b = c.getRandomValues(new Uint8Array(16));
  return Array.from(b, (x) => x.toString(16).padStart(2, "0")).join("");
}
