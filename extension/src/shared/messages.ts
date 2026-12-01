// 后台与页面脚本之间的消息。页面脚本一侧在任务 16 实现。
import type { Hello } from "./proto";
import type { Target } from "./targets";

/** 后台 → 页面脚本：在页面里取图（带页面的 Referer；`blob:` 只能这样取）。 */
export interface FetchMsg {
  type: "glance:fetch";
  url: string;
}
export type FetchReply = { ok: true; data: string /* base64 */ } | { ok: false };

/** 后台 → 页面脚本：左下角提示条。 */
export interface ToastMsg {
  type: "glance:toast";
  kind: "saved" | "exists" | "error" | "progress";
  text: string;
}

/** 后台 → 页面脚本：弹出目录选择框；选定后页面脚本回 `glance:collect`。 */
export interface PickMsg {
  type: "glance:pick";
  src: string;
}

/** 后台 → 顶层框架页面脚本：打开“收集本页图片”弹层。 */
export interface CollectPageMsg {
  type: "glance:collectPage";
}

/** 页面脚本 → 后台：收一批图（投放区、本页图片、选择其他位置后）。 */
export interface CollectMsg {
  type: "glance:collect";
  items: { src: string; shot?: string }[];
  target: Target;
  group: string;
  pageUrl: string;
  title: string;
  /** 弹层里选的标签，只用于这一批；缺省时用扩展里存的标签。 */
  tags?: string[];
}
export interface CollectReply {
  saved: number;
  exists: number;
  failed: number;
}

/** 页面脚本 → 后台：取 hello、最近目标与标签（弹层与目录选择框用）。 */
export interface StateMsg {
  type: "glance:state";
}
export interface StateReply {
  hello: Hello | null;
  recent: Target[];
  tags: string[];
}

/** 页面脚本 → 后台：列某个素材库下一层目录。 */
export interface DirsMsg {
  type: "glance:dirs";
  lib: string;
  rel: string;
}

/** 后台 → 顶层框架页面脚本：让用户拖框选区；选完（选框已移除、宿主已隐藏、画面已重绘）后回 `RegionReply`。 */
export interface SelectRegionMsg {
  type: "glance:selectRegion";
  hint: string;
}
export interface RegionReply {
  rect: { x: number; y: number; w: number; h: number } | null;
  dpr: number;
}

/** 后台 → 顶层框架页面脚本：截图前隐藏、截完恢复扩展自己的界面。 */
export interface HideUiMsg {
  type: "glance:hideUi";
  hidden: boolean;
}

/** 后台 → 顶层框架页面脚本：整页截图的三步（量尺寸、滚动、还原）。 */
export interface FullPrepareMsg {
  type: "glance:fullPrepare";
}
export interface FullPrepareReply {
  pageH: number;
  viewH: number;
  dpr: number;
}
export interface FullScrollMsg {
  type: "glance:fullScroll";
  y: number;
  /** 第二段起为真：隐藏 fixed / sticky 元素。 */
  hide: boolean;
}
export interface FullScrollReply {
  y: number;
}
export interface FullRestoreMsg {
  type: "glance:fullRestore";
}

export type PageToBackground = CollectMsg | StateMsg | DirsMsg;
