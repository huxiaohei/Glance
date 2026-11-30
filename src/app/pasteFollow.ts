import type { FileId } from "../ipc/types";
import type { ImageEntry, ImageList } from "../lib/deriveList";
import { dayKey, wallMs } from "../lib/shotTime";
import { useCatalog } from "../stores/catalog";
import { useGridCtx } from "../stores/gridCtx";
import { useListView } from "../stores/listView";
import { topView, useNav } from "../stores/nav";
import { useSelection } from "../stores/selection";
import { onPasted } from "./paste";
import { getSingleList } from "./singleSource";
import { getEffectiveListing } from "./useImageList";

/** 粘贴后跟随新图的时长：过了就不再选中、不再滚动。 */
export const FOLLOW_MS = 3000;

/**
 * 粘贴后待跟随的一组新图。模块级（与 GridView 里 root.focus 的跟随同理）：切换语言重挂视图树不丢。
 * mine：已选中过时记下“我设的那一组”，用户一改选中就停。
 */
let follow: {
  ids: FileId[];
  until: number;
  mine: { ids: ReadonlySet<FileId>; focus: FileId } | null;
  timer: ReturnType<typeof setTimeout>;
} | null = null;

/** 开始跟随这次粘贴出来的 ids；覆盖上一次。到期时按已到的那些最后做一次再清掉。 */
export function beginFollow(ids: FileId[], now: number = Date.now()): void {
  stopFollow();
  const f: NonNullable<typeof follow> = {
    ids,
    until: now + FOLLOW_MS,
    mine: null,
    timer: setTimeout(() => {
      if (follow !== f) return;
      step(useCatalog.getState().entries, useGridCtx.getState().list, true);
      stopFollow();
    }, FOLLOW_MS),
  };
  follow = f;
  // 后端事件可能先于命令应答到达：新图已在列表里时 GridView 不会再因它们触发一步，这里立刻走一步
  stepFollow(useCatalog.getState().entries, useGridCtx.getState().list, now);
}

export function stopFollow(): void {
  if (follow) clearTimeout(follow.timer);
  follow = null;
}

export function isFollowing(): boolean {
  return follow !== null;
}

/** GridView 在条目或布局变化后调：等新图都到了再选中并滚到第一个，之后每次布局变化再滚一次。 */
export function stepFollow(entries: ReadonlyMap<FileId, ImageEntry>, list: ImageList, now: number = Date.now()): void {
  if (!follow) return;
  if (now >= follow.until) {
    stopFollow();
    return;
  }
  step(entries, list, false);
}

/** final：到期那一刻，不再等没到的 id，也不再等展开后的下一次布局。 */
function step(entries: ReadonlyMap<FileId, ImageEntry>, list: ImageList, final: boolean): void {
  const f = follow;
  if (!f) return;
  const arrived = f.ids.filter((id) => entries.has(id));
  if (!final && arrived.length < f.ids.length) return;
  // 用户已接手（选中不再是我设的那一组）：先停，不再替他展开任何组
  if (f.mine && !isMine(f.mine)) {
    stopFollow();
    return;
  }
  if (expandCollapsed(arrived, entries) && !final) return;
  if (!f.mine) {
    const inList = new Set(list.ids);
    const picked = arrived.filter((id) => inList.has(id));
    if (picked.length === 0) return;
    const ids = new Set(picked);
    useSelection.getState().set({ ids, focus: picked[0], anchor: picked[0] });
    f.mine = { ids, focus: picked[0] };
  }
  useGridCtx.getState().reveal(f.mine.focus);
}

/** 当前选中恰是我设的那一组（集合相等且焦点相同）。 */
function isMine(mine: { ids: ReadonlySet<FileId>; focus: FileId }): boolean {
  const sel = useSelection.getState();
  if (sel.focus !== mine.focus || sel.ids.size !== mine.ids.size) return false;
  for (const id of mine.ids) if (!sel.ids.has(id)) return false;
  return true;
}

/** 把新图所在的折叠组展开（组键与 deriveList 同算法，分组方式取生效值）；展开了返回 true。 */
function expandCollapsed(ids: FileId[], entries: ReadonlyMap<FileId, ImageEntry>): boolean {
  const { groupBy } = getEffectiveListing();
  const keys = new Set<string>();
  for (const id of ids) {
    const e = entries.get(id);
    if (e) keys.add(groupBy === "day" ? dayKey(wallMs(e)) : e.dir);
  }
  let expanded = false;
  for (const key of keys) {
    // toggleCollapsed 是翻转：只对确实折着的组调，否则会把开着的组折上
    const { collapsed, collapsedFor, toggleCollapsed } = useListView.getState();
    if (collapsedFor === groupBy && collapsed.has(key)) {
      toggleCollapsed(key, groupBy);
      expanded = true;
    }
  }
  return expanded;
}

let singleOff: (() => void) | null = null;

/** 单张视图（来源为文件夹）里粘贴：等 id 进了单张列表就切过去，至多 FOLLOW_MS。用户已换图或离开则不切。 */
export function followInSingle(id: FileId): void {
  singleOff?.();
  const start = topView();
  const from = start.kind === "single" ? start.id : null;
  const tryGo = (): boolean => {
    const top = topView();
    if (top.kind !== "single" || top.source !== "folder" || top.id !== from) return true;
    if (!getSingleList().ids.includes(id)) return false;
    useNav.getState().setCurrent(id);
    return true;
  };
  if (tryGo()) return;
  const finish = () => {
    clearTimeout(timer);
    off();
    if (singleOff === finish) singleOff = null;
  };
  const off = useCatalog.subscribe(() => {
    if (tryGo()) finish();
  });
  const timer = setTimeout(finish, FOLLOW_MS);
  singleOff = finish;
}

/** 启动时登记一次：粘贴成功（且不是另存到别处）后选中并跟随新图。返回注销函数。 */
export function startPasteFollow(): () => void {
  onPasted((ids, view) => {
    beginFollow(ids);
    if (view === "single") followInSingle(ids[0]);
  });
  return () => onPasted(() => {});
}
