import { create } from "zustand";
import { EMPTY, prune, type Selection } from "../lib/selection";
import type { FileId } from "../ipc/types";
import type { ImageEntry } from "../lib/deriveList";
import { useCatalog } from "./catalog";
import { useGridCtx } from "./gridCtx";
import { useListView } from "./listView";

export interface SelectionState extends Selection { set(next: Selection): void; clear(): void }

export const useSelection = create<SelectionState>((set) => ({
  ...EMPTY,
  set: (next) => set({ ids: next.ids, focus: next.focus, anchor: next.anchor }),
  clear: () => set((s) => (s.ids === EMPTY.ids && s.focus === null && s.anchor === null ? s : { ...EMPTY })),
}));

// 条目集合变化时修剪选中（焦点所在的图没了就落到相邻的图：网格的列表在 GridView 渲染时才更新，
// 此刻读到的还是变化前的顺序）；换目录（路径变化）时清空，刷新同一目录保留。两者顺序无关。
useCatalog.subscribe((state, prev) => {
  if (state.root?.path !== prev.root?.path && state.root?.generation !== prev.root?.generation) {
    useSelection.getState().clear();
  }
  if (state.listVersion !== prev.listVersion) {
    const cur = useSelection.getState();
    if (cur.ids.size === 0 && cur.focus === null && cur.anchor === null) return;
    const next = prune(cur, state.entries, useGridCtx.getState().list.ids);
    if (next.ids !== cur.ids || next.focus !== cur.focus || next.anchor !== cur.anchor) cur.set(next);
  }
});

/** 有条目位于 dir 或其下级目录。 */
function hasEntriesUnder(entries: ReadonlyMap<FileId, ImageEntry>, dir: string): boolean {
  const prefix = dir + "/";
  for (const e of entries.values()) if (e.dir === dir || e.dir.startsWith(prefix)) return true;
  return false;
}

const within = (d: string, dir: string) => d === dir || d.startsWith(dir + "/");
const parentOf = (d: string) => (d.includes("/") ? d.slice(0, d.lastIndexOf("/")) : "");
/** 列表里不在其他项之下的那些（一次改名或删除报的是整棵子树，取最上面一层）。 */
const tops = (list: string[]) => list.filter((d) => !list.some((o) => o !== d && within(d, o)));

/**
 * 目录集合的一次变化之后，筛选 dir 该变成什么：不受影响返回 undefined；
 * 它（或其上级）被删掉、同时恰有一个同级的新目录出现（改名）时换前缀；否则（删除、撤销新建、移到别处）为 null。
 */
export function followDirFilter(dir: string, removed: string[], added: string[]): string | null | undefined {
  const gone = tops(removed);
  const hit = gone.find((r) => within(dir, r));
  if (hit === undefined) return undefined;
  const fresh = tops(added);
  if (gone.length === 1 && fresh.length === 1 && parentOf(fresh[0]) === parentOf(hit)) {
    return fresh[0] + dir.slice(hit.length);
  }
  return null;
}

// 目录树选中的目录被删除或改名时：改名跟着换前缀，删除回到“全部图片”；根目录（""）不受影响。
// 只在后端报的目录里没有它、它下面也没有图片时才算不在（空文件夹被选中时其他图片的变化不影响它）。
useCatalog.subscribe((state, prev) => {
  const dirsChanged = state.dirsVersion !== prev.dirsVersion;
  if (state.listVersion === prev.listVersion && !dirsChanged) return;
  const lv = useListView.getState();
  let dir = lv.dirFilter;
  if (dir === null || dir === "") return;
  if (dirsChanged && state.root?.generation === prev.root?.generation) {
    const removed = [...prev.dirs].filter((d) => !state.dirs.has(d));
    const added = [...state.dirs].filter((d) => !prev.dirs.has(d));
    const next = followDirFilter(dir, removed, added);
    if (next !== undefined) dir = next;
  }
  if (dir !== null && !state.dirs.has(dir) && !hasEntriesUnder(state.entries, dir)) dir = null;
  if (dir !== lv.dirFilter) lv.setDirFilter(dir);
});
