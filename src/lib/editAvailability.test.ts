import { describe, expect, it } from "vitest";
import type { EditTab, SrcFormat } from "../ipc/types";
import { allNoCompressNames, overwriteAllowedByFormat, tabAvailable } from "./editAvailability";

const TABS: EditTab[] = ["compress", "crop", "removeBg", "convert"];
// 设计 §4.7 的表：压缩、裁剪、去背景、转格式
const TABLE: Record<SrcFormat, [boolean, boolean, boolean, boolean]> = {
  png: [true, true, true, true],
  jpeg: [true, true, true, true],
  webp: [true, true, true, true],
  gif: [false, true, true, true],
  bmp: [false, true, true, true],
  heif: [false, true, true, true],
  avif: [false, true, true, true],
  tga: [false, true, true, true],
  tiff: [false, true, true, true],
  svg: [false, false, false, true],
  psd: [false, false, false, true],
};

describe("tabAvailable", () => {
  for (const [f, row] of Object.entries(TABLE) as [SrcFormat, boolean[]][]) {
    it(`table_${f}`, () => {
      TABS.forEach((tab, i) => expect(tabAvailable(f, tab), `${f}/${tab}`).toBe(row[i]));
    });
  }
});

describe("overwriteAllowedByFormat", () => {
  it("only_svg_and_psd_are_false", () => {
    for (const f of Object.keys(TABLE) as SrcFormat[]) {
      expect(overwriteAllowedByFormat(f), f).toBe(f !== "svg" && f !== "psd");
    }
  });
});

describe("allNoCompressNames", () => {
  it("all_uncompressible", () => {
    expect(allNoCompressNames(["a.tga", "b.TIFF", "c.psd", "d.svg", "e.tif", "f.heic", "g.gif", "h.bmp", "i.avif", "j.heif"])).toBe(true);
  });
  it("mixed_with_png_is_false", () => {
    expect(allNoCompressNames(["a.png", "b.tga"])).toBe(false);
  });
  it("empty_is_false", () => {
    expect(allNoCompressNames([])).toBe(false);
  });
});
