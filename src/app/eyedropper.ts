import type { MouseEvent, PointerEvent } from "react";
import { create } from "zustand";
import { searchPick } from "../ipc/api";
import type { FileId } from "../ipc/types";
import { useFilterUi } from "../stores/filterUi";
import { writeColor } from "./colorCond";

type Anchor = { x: number; y: number };

interface EyedropperState {
  active: boolean;
  /** 取色结果写给哪个颜色条件（null 为新增）。 */
  index: number | null;
  /** 取完或取消后弹层回到的位置。 */
  anchor: Anchor;
}

export const useEyedropper = create<EyedropperState>(() => ({ active: false, index: null, anchor: { x: 0, y: 0 } }));

export const eyedropperActive = (): boolean => useEyedropper.getState().active;

/** 最近一次取色的时刻：取色后紧跟的双击不再进入单张视图。 */
let lastPickAt = 0;
const DBLCLICK_GUARD_MS = 600;

/** 开始取色：弹层先收起（它开着时快捷键都被拦），网格光标变十字。 */
export function startEyedropper(index: number | null, anchor: Anchor): void {
  useFilterUi.getState().close();
  useEyedropper.setState({ active: true, index, anchor });
}

function reopen(index: number | null): void {
  const { anchor } = useEyedropper.getState();
  useFilterUi.getState().show("color", anchor, index ?? undefined);
}

/** 退出吸管并让颜色弹层回来。 */
export function cancelEyedropper(): void {
  const { active, index } = useEyedropper.getState();
  if (!active) return;
  useEyedropper.setState({ active: false });
  reopen(index);
}

/** 取到颜色：写进条件、退出吸管、弹层回来（编辑刚写的那一个）。 */
function finish(hex: string): void {
  const { index } = useEyedropper.getState();
  const at = writeColor(index, { target: { hex } });
  useEyedropper.setState({ active: false });
  lastPickAt = Date.now();
  reopen(at ?? index);
}

/**
 * 点中的缩略图换成它在图上的比例坐标（0..1，相对按方向摆正后的图）。
 * 缩略图是 object-fit: contain 显示的，图两侧或上下有留白：点在留白上、或图还没加载出来时返回 null（不取色）。
 */
export function pickPoint(target: EventTarget | null, clientX: number, clientY: number): { id: FileId; x: number; y: number } | null {
  const el = target as Element | null;
  const cell = el?.closest?.<HTMLElement>(".thumb-cell");
  const img = cell?.querySelector<HTMLImageElement>("img.thumb-img");
  if (!cell || !img || !img.naturalWidth || !img.naturalHeight) return null;
  const box = img.getBoundingClientRect();
  if (box.width <= 0 || box.height <= 0) return null;
  const k = Math.min(box.width / img.naturalWidth, box.height / img.naturalHeight);
  const w = img.naturalWidth * k;
  const h = img.naturalHeight * k;
  const left = box.left + (box.width - w) / 2;
  const top = box.top + (box.height - h) / 2;
  const x = (clientX - left) / w;
  const y = (clientY - top) / h;
  if (x < 0 || x > 1 || y < 0 || y > 1) return null;
  return { id: Number(cell.dataset.id), x, y };
}

let picking = false;

/** 网格里挂在捕获阶段：吸管中按下不选中、不拖拽、不框选。 */
export function onEyedropperPointerDown(e: PointerEvent): void {
  if (!eyedropperActive()) return;
  e.stopPropagation();
  e.preventDefault();
}

/** 吸管中的点击：取色，不触发格子上的按钮与别的点击处理。 */
export function onEyedropperClick(e: MouseEvent): void {
  if (!eyedropperActive()) return;
  e.stopPropagation();
  e.preventDefault();
  const p = pickPoint(e.target, e.clientX, e.clientY);
  if (!p || picking) return;
  picking = true;
  void Promise.resolve()
    .then(() => searchPick(p.id, p.x, p.y))
    .then((hex) => {
      if (hex && eyedropperActive()) finish(hex);
    })
    .catch(() => {})
    .finally(() => {
      picking = false;
    });
}

/** 吸管中与取色后一小会儿内的双击不进入单张视图。 */
export function onEyedropperDoubleClick(e: MouseEvent): void {
  if (!eyedropperActive() && Date.now() - lastPickAt > DBLCLICK_GUARD_MS) return;
  e.stopPropagation();
  e.preventDefault();
}

/** 测试用：复位。 */
export function resetEyedropper(): void {
  useEyedropper.setState({ active: false, index: null, anchor: { x: 0, y: 0 } });
  lastPickAt = 0;
  picking = false;
}
