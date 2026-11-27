import { useCallback, useLayoutEffect, useMemo, useRef } from "react";
import type { FileId } from "../../ipc/types";
import { svgTileUrl, tileRequest } from "../../lib/svgTile";
import type { Size } from "../../lib/viewport";
import type { SettledView } from "./useStageViewport";

const validSize = (s: Size | null | undefined): s is Size => !!s && s.w > 0 && s.h > 0;

/**
 * SVG 放大后的锐利图块。layer 是与底图同一套 transform 的图块层（宽高为底图像素），为 null 时不做图块，
 * 返回的两个回调也为 undefined（视口因此不设计时器）。
 *
 * - onMove：视口一动就藏起图块，并作废在途的请求；
 * - onSettle：停下后按可见区域算一块（tileRequest），新建 `<img>` 换进图块层；加载完成时只有请求之后
 *   没有再动、id 没变、图块层还是同一个才显示，按底图像素定位。
 *
 * 倍率换算：后端的 zoom 相对 SVG 的 100% 尺寸（`full`，即条目的宽高）；底图（`base`）一般就是 100%，
 * 长边超过显示上限时按长边缩小过（短边取整）。k = 底图长边 / 100% 长边，是“每个 100% 像素合多少底图像素”，
 * 送给 tileRequest 的倍率是 scale × k、尺寸是 full；回来后按底图像素 = 输出像素 / zoom × k 定位。
 * 条目宽高未知时不补图块。
 */
export function useSvgTile(args: {
  id: FileId;
  layer: HTMLElement | null;
  box: HTMLElement | null;
  base: Size | null;
  full: Size | null;
}): { onSettle?: (vp: SettledView) => void; onMove?: () => void } {
  const { id, layer, box, base, full } = args;
  const st = useRef({
    id,
    layer: null as HTMLElement | null,
    box: null as HTMLElement | null,
    base: null as Size | null,
    full: null as Size | null,
    // 每次视口变化、发出请求、换图、换图块层都加一；图块回来时与发出时不同就丢弃
    seq: 0,
  }).current;

  useLayoutEffect(() => {
    if (st.id !== id || st.layer !== layer) st.seq++;
    st.id = id;
    st.layer = layer;
    st.box = box;
    st.base = base;
    st.full = full;
  });

  const onMove = useCallback(() => {
    st.seq++;
    const ly = st.layer;
    if (!ly) return;
    for (const el of ly.children) el.classList.remove("is-shown");
  }, [st]);

  const onSettle = useCallback(
    (vp: SettledView) => {
      const my = ++st.seq;
      const ly = st.layer;
      const bx = st.box;
      const b = st.base;
      const f = st.full;
      // 100% 尺寸未知时不补图块（倍率无从换算）
      if (!ly || !bx || !validSize(b) || !validSize(f)) {
        ly?.replaceChildren();
        return;
      }
      // 后端按长边缩到显示上限、只对短边取整：倍率按长边算
      const k = Math.max(b.w, b.h) / Math.max(f.w, f.h);
      const r = tileRequest({
        scale: vp.scale * k,
        tx: vp.tx,
        ty: vp.ty,
        natW: f.w,
        natH: f.h,
        boxW: bx.clientWidth,
        boxH: bx.clientHeight,
        dpr: window.devicePixelRatio || 1,
      });
      if (!r) {
        ly.replaceChildren();
        return;
      }
      const reqId = st.id;
      const z = r.zoomMilli / 1000;
      const img = document.createElement("img");
      img.className = "svg-tile";
      img.alt = "";
      img.draggable = false;
      img.style.left = `${(r.x / z) * k}px`;
      img.style.top = `${(r.y / z) * k}px`;
      img.style.width = `${(r.w / z) * k}px`;
      img.style.height = `${(r.h / z) * k}px`;
      img.addEventListener(
        "load",
        () => {
          if (st.seq !== my || st.id !== reqId || st.layer !== ly) return;
          img.classList.add("is-shown");
        },
        { once: true },
      );
      img.src = svgTileUrl(reqId, r);
      // 新的请求作废旧的：旧图块移出图块层
      ly.replaceChildren(img);
    },
    [st],
  );

  const on = layer !== null;
  return useMemo(() => (on ? { onSettle, onMove } : {}), [on, onSettle, onMove]);
}
