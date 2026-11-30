import { describe, expect, it } from "vitest";
import { pasteStamp } from "./pasteStamp";

describe("pasteStamp", () => {
  it("用本地时间各字段拼成 YYYYMMDD_HHMMSS", () => {
    expect(pasteStamp(new Date(2026, 10, 27, 15, 30, 12))).toBe("20261127_153012");
  });
  it("个位数的月日时分秒补零", () => {
    expect(pasteStamp(new Date(2027, 0, 5, 3, 4, 9))).toBe("20270105_030409");
  });
});
