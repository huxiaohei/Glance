import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { create, type StoreApi, type UseBoundStore } from "zustand";
import { showImageMenu } from "../../app/contextMenu";
import type { FileId } from "../../ipc/types";
import type { ImageEntry } from "../../lib/deriveList";
import { glanceUrl } from "../../lib/glanceUrl";
import { markSwitchPainted } from "../../lib/perfMarks";
import { isSvgName } from "../../lib/svgTile";
import type { Size } from "../../lib/viewport";
import { useSingleEntry } from "../../app/singleSource";
import { tabUnsupported, useEditUi } from "../../stores/editUi";
import { useThumbs } from "../../stores/thumbs";
import CropStage from "../edit/CropStage";
import EditLayer from "../edit/EditLayer";
import StageFailure from "./StageFailure";
import type { Loaded, Preloader } from "./preloader";
import { useStageViewport, type StageApi } from "./useStageViewport";
import { useSvgTile } from "./useSvgTile";

export type { StageApi };

/** 当前画面的缩放接口，供单张视图的命令调用；没有画面时为 null。 */
export const useStageApi: UseBoundStore<StoreApi<{ api: StageApi | null }>> = create<{ api: StageApi | null }>(() => ({
  api: null,
}));

/** 画面上当前图已解码原图的像素宽高（还没有时为 0）；信息条据此判断“已缩小显示”。 */
export const useStageNatural: UseBoundStore<StoreApi<{ id: FileId | null; w: number; h: number }>> = create<{
  id: FileId | null;
  w: number;
  h: number;
}>(() => ({ id: null, w: 0, h: 0 }));

/** 文件版本：修改时间与大小。缩略图的 v 用同样的写法。 */
export const versionOf = (entry: Pick<ImageEntry, "mtimeMs" | "size">) => `${entry.mtimeMs}-${entry.size}`;

/** 原图地址：带文件版本，内容变化时地址随之变化。对比篮的条目（BasketItem）也用它。 */
export function imageUrl(entry: Pick<ImageEntry, "id" | "mtimeMs" | "size">): string {
  return glanceUrl(`image/${entry.id}?v=${versionOf(entry)}`);
}

/** 上一次放进画面的原图。 */
interface ShownFull { id: FileId; url: string; img: HTMLImageElement; size: Size | null }

/** 预加载器里 (id, url) 这一项的状态；就绪或失败时重新渲染。 */
function useLoaded(preloader: Preloader, id: FileId, url: string | null): Loaded | null {
  const subscribe = useCallback(
    (cb: () => void) => preloader.subscribe((changed) => {
      if (changed === id) cb();
    }),
    [preloader, id],
  );
  return useSyncExternalStore(subscribe, () => (url ? preloader.get(id, url) : null));
}

/**
 * 单张视图的画面。显示规则：当前图已解码 → 直接把预加载器解码好的元素放进画面；否则先铺它已就绪、
 * 且与条目当前版本一致的缩略图（按原图像素尺寸、与原图同一变换，换上原图时不跳），没有这样的缩略图或
 * 尺寸未知时画面留空；解码失败 → 问过原因后显示“无法读取”或缺系统解码组件的说明（StageFailure）。编辑模式中结果图层（EditLayer）叠在原图上、跟随同一视口。换了一张图时旧图不会留在画面上；同一张图被改写时，
 * 新版本解码完成（或失败）前保留旧图，按旧尺寸与旧视口显示。左下角显示当前比例；children 叠在画面之上。
 * SVG（按条目扩展名认）不在编辑中时，叠层通道挂的是锐利图块层（useSvgTile）：放大停下后补出按设备像素渲染的一块。
 */
export default function Stage({ id, preloader, children }: { id: FileId; preloader: Preloader; children?: ReactNode }) {
  const entry = useSingleEntry(id);
  const thumb = useThumbs((s) => s.ready.get(id));
  const [box, setBox] = useState<HTMLDivElement | null>(null);
  const [slot, setSlot] = useState<HTMLDivElement | null>(null);
  const [under, setUnder] = useState<HTMLImageElement | null>(null);
  // 编辑模式中：结果图层叠在原图之上，跟随同一个视口
  const editing = useEditUi((s) => s.status !== "idle" && s.id === id);
  // 裁剪页：CropStage 盖住画面，固定适应窗口
  const cropping = useEditUi((s) => s.status !== "idle" && s.id === id && s.tab === "crop" && s.opened !== null && !tabUnsupported(s));
  const [overlay, setOverlay] = useState<HTMLDivElement | null>(null);
  // SVG 的锐利图块层：与原图同一套 transform，编辑中不挂（编辑结果层占用叠层通道）
  const [tileLayer, setTileLayer] = useState<HTMLDivElement | null>(null);
  // 去背景“按颜色”：单击画面取背景色（吸管）
  const picking = useEditUi(
    (s) => s.status !== "idle" && s.id === id && s.opened !== null && s.tab === "removeBg" && !tabUnsupported(s) && s.removeBg.mode === "color",
  );

  const w = entry?.width;
  const h = entry?.height;
  const size = useMemo<Size | null>(() => (w && h ? { w, h } : null), [w, h]);
  const url = entry ? imageUrl(entry) : null;
  const svg = !!entry && isSvgName(entry.name) && !editing;
  const loaded = useLoaded(preloader, id, url);
  const full = loaded?.state === "ready" ? loaded.img : null;
  const failed = loaded?.state === "error";

  // 同一张图改写后（地址变了）新版本还没解码好：继续显示上一次的原图，连同它的尺寸与视口。
  // 条目已被移除（图被删了）时不保留
  const lastFull = useRef<ShownFull | null>(null);
  const prev = lastFull.current;
  const hold = !full && !failed && entry && prev && prev.id === id && prev.url !== url ? prev : null;
  const display = full ?? hold?.img ?? null;

  // 垫底的缩略图要按原图尺寸铺放：尺寸未知时不垫；缩略图须是当前版本的，旧内容不按新尺寸拉伸
  const thumbOk = !!thumb && !!entry && thumb.v === versionOf(entry);
  const thumbUrl = !display && !failed && size && thumbOk ? glanceUrl(`thumb/${id}/${thumb.tier}?v=${thumb.v}`) : null;
  const shown = display ?? (thumbUrl ? under : null);

  // 只记画面上的原图：画面上没有原图（换了图未命中、占位）时清掉，回到同一 id 时不会翻出旧元素
  useLayoutEffect(() => {
    if (full && url) lastFull.current = { id, url, img: full, size };
    else if (!hold) lastFull.current = null;
  }, [full, hold, id, url, size]);

  useLayoutEffect(() => {
    useStageNatural.setState({ id, w: full?.naturalWidth ?? 0, h: full?.naturalHeight ?? 0 });
  }, [id, full]);
  useEffect(() => () => useStageNatural.setState({ id: null, w: 0, h: 0 }), []);

  // 解码好的元素由预加载器持有，直接放进画面（不经过 React 的子节点），换图只是一次替换
  useLayoutEffect(() => {
    if (!slot) return;
    if (!display) {
      slot.replaceChildren();
      return;
    }
    display.className = "stage-img";
    display.alt = "";
    display.draggable = false;
    slot.replaceChildren(display);
  }, [slot, display]);

  // 解码好的原图按它自己的自然尺寸铺放（引擎对方向的处理、条目尺寸过时都可能与条目的宽高不符）；
  // 条目尺寸只用于垫底的缩略图与解码之前
  const nw = display?.naturalWidth ?? 0;
  const nh = display?.naturalHeight ?? 0;
  const natural = useMemo<Size | null>(() => (nw > 0 && nh > 0 ? { w: nw, h: nh } : null), [nw, nh]);
  const vpSize = natural ?? (hold ? hold.size : size);
  // 单击取色：视口给出的是显示尺寸（vpSize）下的坐标，按后端转正后的全尺寸换算，向下取整并夹到范围内
  const onTap = useCallback(
    (ix: number, iy: number) => {
      const s = useEditUi.getState();
      const o = s.opened;
      if (s.status === "idle" || s.id !== id || !o || s.tab !== "removeBg" || s.removeBg.mode !== "color") return;
      const w = vpSize?.w ?? shown?.naturalWidth ?? 0;
      const h = vpSize?.h ?? shown?.naturalHeight ?? 0;
      if (w <= 0 || h <= 0) return;
      const clamp = (v: number, n: number) => Math.min(n - 1, Math.max(0, Math.floor(v)));
      void s.pick(clamp((ix * o.width) / w, o.width), clamp((iy * o.height) / h, o.height));
    },
    [id, vpSize, shown],
  );
  // 同一张图改写后还在沿用旧图时不补图块：图块会按新内容渲染，与画面上的旧图对不上
  const tilesOn = svg && !hold;
  const tiles = useSvgTile({ id, layer: tilesOn ? tileLayer : null, box, base: vpSize, full: size });
  const { api, percent } = useStageViewport({
    box,
    img: shown,
    size: vpSize,
    imageKey: hold ? hold.url : (url ?? ""),
    overlay: editing ? overlay : tilesOn ? tileLayer : null,
    onTap,
    onSettle: tiles.onSettle,
    onMove: tiles.onMove,
  });

  useEffect(() => {
    useStageApi.setState({ api });
    return () => {
      if (useStageApi.getState().api === api) useStageApi.setState({ api: null });
    };
  }, [api]);

  // 新内容（原图、缩略图或占位）提交后的第二帧记录切图耗时：第一帧的回调在该帧的样式、布局、绘制之前，
  // 第二帧开始时上一帧已经画出。垫底的缩略图要等它加载完成才开始数帧
  const painted = shown ?? (failed ? url : null);
  useLayoutEffect(() => {
    if (painted === null) return;
    let first = 0;
    let second = 0;
    const schedule = () => {
      first = requestAnimationFrame(() => {
        second = requestAnimationFrame(() => markSwitchPainted());
      });
    };
    const waiting = typeof painted !== "string" && painted === under && !painted.complete ? painted : null;
    if (waiting) waiting.addEventListener("load", schedule, { once: true });
    else schedule();
    return () => {
      waiting?.removeEventListener("load", schedule);
      cancelAnimationFrame(first);
      cancelAnimationFrame(second);
    };
  }, [painted, under]);

  return (
    <div
      className={`stage${picking ? " is-picking" : ""}`}
      ref={setBox}
      onContextMenu={(e) => {
        e.preventDefault();
        void showImageMenu();
      }}
    >
      {editing && <EditLayer onEl={setOverlay} />}
      <div className="stage-layer" ref={setSlot} />
      {thumbUrl && (
        <img key={thumbUrl} ref={setUnder} className="stage-img stage-underlay" src={thumbUrl} alt="" draggable={false} />
      )}
      {tilesOn && <div className="svg-tiles" ref={setTileLayer} />}
      {failed && entry && url && (
        <StageFailure id={id} url={url} name={entry.name} retry={() => preloader.retry(id)} />
      )}
      {percent > 0 && shown && !cropping && <div className="stage-percent">{percent}%</div>}
      {cropping && <CropStage />}
      {children}
    </div>
  );
}
