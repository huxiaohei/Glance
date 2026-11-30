const p2 = (n: number) => String(n).padStart(2, "0");

/** 本地时间拼成 YYYYMMDD_HHMMSS，供后端给粘贴的位图起名（pasted_<时间>.png）。 */
export function pasteStamp(d: Date): string {
  return `${d.getFullYear()}${p2(d.getMonth() + 1)}${p2(d.getDate())}_${p2(d.getHours())}${p2(d.getMinutes())}${p2(d.getSeconds())}`;
}
