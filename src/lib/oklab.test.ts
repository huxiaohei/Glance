import { describe, expect, it } from "vitest";
import { hexToRgb, hsvToRgb, PRESETS, rgbToHex } from "./oklab";

describe("oklab 辅助", () => {
  it("hexToRgb", () => {
    expect(hexToRgb("#E0457B")).toEqual([224, 69, 123]);
    expect(hexToRgb("e0457b")).toEqual([224, 69, 123]);
    expect(hexToRgb("#fff")).toEqual([255, 255, 255]);
    expect(hexToRgb("#12")).toBeNull();
    expect(hexToRgb("#GGGGGG")).toBeNull();
  });
  it("rgbToHex 大写、补零、夹到范围内", () => {
    expect(rgbToHex(224, 69, 123)).toBe("#E0457B");
    expect(rgbToHex(0, 5, 300)).toBe("#0005FF");
    expect(rgbToHex(-3, 0.4, 15.6)).toBe("#000010");
  });
  it("hsvToRgb", () => {
    expect(hsvToRgb(0, 1, 1)).toEqual([255, 0, 0]);
    expect(hsvToRgb(120, 1, 1)).toEqual([0, 255, 0]);
    expect(hsvToRgb(240, 1, 1)).toEqual([0, 0, 255]);
    expect(hsvToRgb(360, 1, 1)).toEqual([255, 0, 0]);
    expect(hsvToRgb(60, 0, 0.5)).toEqual([128, 128, 128]);
    expect(hsvToRgb(180, 1, 0)).toEqual([0, 0, 0]);
  });
  it("十六格预设按草图顺序", () => {
    expect(PRESETS.map((p) => p.key)).toEqual([
      "red", "orange", "yellow", "green", "cyan", "blue", "purple", "rose",
      "brown", "beige", "white", "gray", "black", "lowSat", "vivid", "alpha",
    ]);
    expect(PRESETS[0].swatch).toBe("#E5484D");
    expect(PRESETS[7].swatch).toBe("#E0457B");
  });
});
