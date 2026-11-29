import { t, type MessageKey } from "../i18n";

/** 返回值与 Date.prototype.getTimezoneOffset 同号同单位：分钟，UTC+8 为 -480。 */
export type OffsetFn = (utcMs: number) => number;

export const localOffset: OffsetFn = (utcMs) => new Date(utcMs).getTimezoneOffset();

/** 墙上时间（毫秒）：拍摄时间本身就是墙上时间；否则把修改时间按那一刻的偏移换成当地墙上时间。 */
export function wallMs(
  e: { shotMs?: number; mtimeMs: number },
  offset: OffsetFn = localOffset,
): number {
  return e.shotMs ?? e.mtimeMs - offset(e.mtimeMs) * 60000;
}

/** 墙上毫秒的 "YYYY-MM-DD"（用 UTC 取年月日）。 */
export function dayKey(wall: number): string {
  const d = new Date(wall);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getUTCFullYear()}-${p(d.getUTCMonth() + 1)}-${p(d.getUTCDate())}`;
}

/** "YYYY-MM-DD" 转成界面文字。 */
export function formatDay(key: string): string {
  const [y, m, d] = key.split("-").map(Number);
  return t("date.day", { y, mon: t(`date.month.${m}` as MessageKey), d });
}
