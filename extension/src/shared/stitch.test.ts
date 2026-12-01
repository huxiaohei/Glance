import { describe, expect, it } from "vitest";
import { cropRect, planScroll, shotStamp } from "./stitch";

describe("planScroll", () => {
  it("exact multiples", () => {
    expect(planScroll(3000, 1000, 1)).toEqual({ offsets: [0, 1000, 2000], outHeight: 3000, truncated: false });
  });
  it("last segment aligns to page bottom", () => {
    expect(planScroll(2500, 1000, 1).offsets).toEqual([0, 1000, 1500]);
  });
  it("short page is one segment", () => {
    expect(planScroll(600, 1000, 1)).toEqual({ offsets: [0], outHeight: 600, truncated: false });
  });
  it("caps output at 20000 device pixels", () => {
    const p = planScroll(30000, 1000, 2);
    expect(p.outHeight).toBe(20000);
    expect(p.truncated).toBe(true);
    expect(Math.max(...p.offsets)).toBeLessThanOrEqual(9000);
    expect(p.offsets.at(-1)).toBe(9000);
  });
  it("exactly at the cap is not truncated", () => {
    expect(planScroll(10000, 1000, 2).truncated).toBe(false);
  });
});

describe("cropRect", () => {
  it("scales by dpr", () => {
    expect(cropRect({ x: 10, y: 20, w: 100, h: 50 }, 2)).toEqual({ x: 20, y: 40, w: 200, h: 100 });
  });
  it("rounds fractional dpr", () => {
    expect(cropRect({ x: 1, y: 1, w: 3, h: 3 }, 1.25)).toEqual({ x: 1, y: 1, w: 4, h: 4 });
  });
});

describe("shotStamp", () => {
  it("formats local time", () => {
    expect(shotStamp(new Date(2026, 11, 2, 14, 32, 0))).toBe("20261202_143200");
    expect(shotStamp(new Date(2026, 0, 5, 3, 4, 5))).toBe("20260105_030405");
  });
});
