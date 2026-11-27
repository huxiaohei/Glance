import type { FileId } from "../ipc/types";
import { glanceUrl } from "./glanceUrl";

/** 一块锐利图块：按 zoomMilli / 1000 倍（相对 SVG 的 100% 尺寸）渲染后画面里的 (x, y, w, h)，单位是输出像素。 */
export interface TileRect {
  zoomMilli: number;
  x: number;
  y: number;
  w: number;
  h: number;
}

/** 图块宽高的上限（与后端一致）。 */
export const TILE_MAX = 4096;
/** zoomMilli 的上限（与后端一致）。 */
export const ZOOM_MILLI_MAX = 64000;
/** 缩放或平移停下这么久之后才请求图块。 */
export const TILE_SETTLE_MS = 150;

/** 按扩展名认 SVG（不区分大小写）。 */
export function isSvgName(name: string): boolean {
  const dot = name.lastIndexOf(".");
  return dot > 0 && name.slice(dot + 1).toLowerCase() === "svg";
}

/** 一个方向上的输出像素区间：可见部分向外取整，不超出整幅画面；超过上限时以中心裁成上限。 */
function axis(v0: number, v1: number, zoom: number, full: number): [number, number] {
  let lo = Math.max(0, Math.floor(v0 * zoom));
  const hi = Math.min(full, Math.ceil(v1 * zoom));
  let len = hi - lo;
  if (len > TILE_MAX) {
    lo = Math.min(full - TILE_MAX, Math.max(0, Math.round((lo + hi) / 2 - TILE_MAX / 2)));
    len = TILE_MAX;
  }
  return [lo, len];
}

/**
 * 当前视口要补的锐利图块。`scale` 是底图像素到 CSS 像素的倍率，`tx` / `ty` 是底图左上角在舞台里的 CSS 位置，
 * `natW` / `natH` 是底图（= SVG 的 100% 尺寸）的宽高，`boxW` / `boxH` 是舞台的 CSS 尺寸。
 * 一个底图像素占的设备像素数（scale × dpr）不大于 1 时不需要图块，返回 null；画面不在舞台里也返回 null。
 * 坐标按夹到上限之后的倍率算，与后端渲染的一致。
 */
export function tileRequest(a: {
  scale: number;
  tx: number;
  ty: number;
  natW: number;
  natH: number;
  boxW: number;
  boxH: number;
  dpr: number;
}): TileRect | null {
  const raw = a.scale * a.dpr;
  if (!(raw > 1) || !Number.isFinite(raw) || !(a.natW > 0) || !(a.natH > 0) || !(a.boxW > 0) || !(a.boxH > 0)) return null;
  const zoomMilli = Math.min(ZOOM_MILLI_MAX, Math.round(raw * 1000));
  const zoom = zoomMilli / 1000;
  // 可见区域（底图像素）= 舞台框 ∩ 画面
  const x0 = Math.max(0, -a.tx / a.scale);
  const x1 = Math.min(a.natW, (a.boxW - a.tx) / a.scale);
  const y0 = Math.max(0, -a.ty / a.scale);
  const y1 = Math.min(a.natH, (a.boxH - a.ty) / a.scale);
  if (!(x1 > x0) || !(y1 > y0)) return null;
  // 整幅画面在该倍率下的输出尺寸：与后端一样四舍五入
  const [x, w] = axis(x0, x1, zoom, Math.max(1, Math.round(a.natW * zoom)));
  const [y, h] = axis(y0, y1, zoom, Math.max(1, Math.round(a.natH * zoom)));
  if (w <= 0 || h <= 0) return null;
  return { zoomMilli, x, y, w, h };
}

/** 锐利图块的地址：只带 FileId 与数字。 */
export function svgTileUrl(id: FileId, r: TileRect): string {
  return glanceUrl(`svgtile/${id}/${r.zoomMilli}/${r.x}/${r.y}/${r.w}/${r.h}`);
}
