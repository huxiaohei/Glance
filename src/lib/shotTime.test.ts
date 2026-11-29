import { afterEach, describe, expect, it } from "vitest";
import { setLanguage } from "../i18n";
import { dayKey, formatDay, localOffset, wallMs, type OffsetFn } from "./shotTime";

const east8: OffsetFn = () => -480;
const west5: OffsetFn = () => 300;

describe("shotTime", () => {
  afterEach(() => setLanguage("system"));

  it("拍摄时间优先，不受偏移影响", () => {
    expect(wallMs({ shotMs: 1_793_714_709_250, mtimeMs: 0 }, east8)).toBe(1_793_714_709_250);
  });
  it("没有拍摄时间时把修改时间换成当地墙上时间", () => {
    const utc = Date.UTC(2026, 10, 3, 16, 30);
    expect(dayKey(wallMs({ mtimeMs: utc }, east8))).toBe("2026-11-04");
    expect(dayKey(wallMs({ mtimeMs: utc }, west5))).toBe("2026-11-03");
  });
  it("偏移按那一刻取（夏令时）", () => {
    const dst: OffsetFn = (ms) => (ms < Date.UTC(2026, 10, 1, 6) ? 240 : 300);
    expect(dayKey(wallMs({ mtimeMs: Date.UTC(2026, 10, 1, 3, 30) }, dst))).toBe("2026-10-31");
    expect(dayKey(wallMs({ mtimeMs: Date.UTC(2026, 10, 2, 4, 30) }, dst))).toBe("2026-11-01");
  });
  it("半小时时区", () => {
    expect(dayKey(wallMs({ mtimeMs: Date.UTC(2026, 10, 3, 18, 45) }, () => -330))).toBe("2026-11-04");
  });
  it("dayKey 补零", () => expect(dayKey(Date.UTC(2026, 0, 5))).toBe("2026-01-05"));
  it("formatDay 中英文", () => {
    setLanguage("zh-CN");
    expect(formatDay("2026-11-03")).toBe("2026 年 11 月 3 日");
    setLanguage("en");
    expect(formatDay("2026-11-03")).toBe("Nov 3, 2026");
  });
  it("localOffset 等于 getTimezoneOffset", () => {
    const ms = Date.UTC(2026, 6, 1, 12);
    expect(localOffset(ms)).toBe(new Date(ms).getTimezoneOffset());
  });
});
