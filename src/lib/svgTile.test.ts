import { describe, expect, it } from "vitest";
import { isSvgName, svgTileUrl, tileRequest } from "./svgTile";

const base = { scale: 1, tx: 0, ty: 0, natW: 100, natH: 100, boxW: 800, boxH: 600, dpr: 1 };

describe("tileRequest", () => {
  it("fit_view_no_tile：scale × dpr 不大于 1 时不请求", () => {
    expect(tileRequest({ ...base, scale: 1, dpr: 1 })).toBeNull();
    expect(tileRequest({ ...base, scale: 0.5, dpr: 2 })).toBeNull();
    expect(tileRequest({ ...base, scale: 0.4, dpr: 2 })).toBeNull();
    expect(tileRequest({ ...base, scale: 0.6, dpr: 2 })).not.toBeNull();
  });

  it("zoomed_visible_region：可见区域换成输出像素", () => {
    const r = tileRequest({ ...base, natW: 100, natH: 100, scale: 8, dpr: 2, boxW: 800, boxH: 600, tx: 0, ty: 0 })!;
    expect(r.zoomMilli).toBe(16000);
    expect(r.x).toBe(0);
    expect(r.w).toBe(1600);
    expect(r.y).toBe(0);
    expect(r.h).toBeLessThanOrEqual(1200);
    expect(r.h).toBe(1200);
  });

  it("只取画面与舞台的交集；坐标向外取整", () => {
    // 画面 100×50，scale 4 → 400×200 CSS 像素，左上角在 (-10.5, 20)
    const r = tileRequest({ ...base, natW: 100, natH: 50, scale: 4, dpr: 1, boxW: 300, boxH: 600, tx: -10.5, ty: 20 })!;
    expect(r.zoomMilli).toBe(4000);
    // x: 10.5 / 4 * 4 = 10.5 → 10；右边 (300 + 10.5) → 311
    expect(r.x).toBe(10);
    expect(r.w).toBe(301);
    // 纵向：画面整高 200，舞台更高 → 0..200
    expect(r.y).toBe(0);
    expect(r.h).toBe(200);
  });

  it("clamped_to_4096_around_center：超出就以可见区域中心裁成 4096", () => {
    // 画面 1000×1000，zoom 16 → 16000；可见 CSS 3000×2000（dpr 2 → scale 8）
    const r = tileRequest({ ...base, natW: 1000, natH: 1000, scale: 8, dpr: 2, boxW: 3000, boxH: 2000, tx: -800, ty: -400 })!;
    expect(r.zoomMilli).toBe(16000);
    // 横向可见：输出 1600..7600，中心 4600 → 2552..6648
    expect(r.w).toBe(4096);
    expect(r.x).toBe(2552);
    // 纵向可见：输出 800..4800（4000，不裁）
    expect(r.y).toBe(800);
    expect(r.h).toBe(4000);
  });

  it("offscreen_returns_null：画面不在舞台里", () => {
    expect(tileRequest({ ...base, scale: 4, tx: 900, ty: 0 })).toBeNull();
    expect(tileRequest({ ...base, scale: 4, tx: -400, ty: 0 })).toBeNull();
    expect(tileRequest({ ...base, scale: 4, tx: 0, ty: 600 })).toBeNull();
    expect(tileRequest({ ...base, scale: 4, tx: 0, ty: -400 })).toBeNull();
  });

  it("zoom_capped_64000：倍率夹到 64000，坐标按夹后的倍率算", () => {
    const r = tileRequest({ ...base, natW: 10, natH: 10, scale: 100, dpr: 2, boxW: 800, boxH: 600, tx: 0, ty: 0 })!;
    expect(r.zoomMilli).toBe(64000);
    // 可见 8×6 底图像素 → ×64
    expect(r.x).toBe(0);
    expect(r.w).toBe(512);
    expect(r.h).toBe(384);
  });

  it("尺寸或倍率无效时不请求", () => {
    expect(tileRequest({ ...base, scale: 4, natW: 0 })).toBeNull();
    expect(tileRequest({ ...base, scale: Number.NaN })).toBeNull();
    expect(tileRequest({ ...base, scale: 4, boxW: 0 })).toBeNull();
  });
});

describe("svgTileUrl / isSvgName", () => {
  it("只带 FileId 与数字", () => {
    expect(svgTileUrl(7, { zoomMilli: 2000, x: 1, y: 2, w: 3, h: 4 })).toMatch(/\/svgtile\/7\/2000\/1\/2\/3\/4$/);
  });

  it("按扩展名认 SVG，不区分大小写", () => {
    expect(isSvgName("a.svg")).toBe(true);
    expect(isSvgName("A.SVG")).toBe(true);
    expect(isSvgName("a.svg.png")).toBe(false);
    expect(isSvgName("svg")).toBe(false);
  });
});
