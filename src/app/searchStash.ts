import type { RootInfo, SearchQuery } from "../ipc/types";
import { isScoreSort } from "../lib/deriveList";
import { isSearchRoot } from "../lib/rootKind";
import { hasText } from "../lib/searchQuery";
import { useCatalog } from "../stores/catalog";
import { setPendingScroll, useGridCtx } from "../stores/gridCtx";
import { useListView } from "../stores/listView";
import { useSearch, type Counts, type Stash } from "../stores/search";
import { useSelection } from "../stores/selection";

/**
 * 搜索会话（设计 9.2）开始与结束那一刻对各仓库的改动。由 openFolder 的 begin 在目录会话真正切换时调用，
 * 与打开文件夹共用同一个打开序号与事件缓冲。
 */

/** 查询对应的搜索专用排序：查相似按相似度，有文字按相关度，否则不用。 */
export function scoreSortFor(q: SearchQuery): "relevance" | "similarity" | null {
  if (q.similar) return "similarity";
  return hasText(q) ? "relevance" : null;
}

/** 记下当前文件夹的网格现场。搜索专用的排序换回进入搜索前的排序。 */
export function takeStash(root: RootInfo): Stash {
  const cat = useCatalog.getState();
  const lv = useListView.getState();
  const sel = useSelection.getState();
  return {
    root,
    entries: cat.entries,
    list: {
      sort: isScoreSort(lv.sort) ? (lv.sortBeforeSearch ?? lv.fallbackSort) : lv.sort,
      groupBy: lv.groupBy,
      dirFilter: lv.dirFilter,
      collapsed: lv.collapsed,
      collapsedFor: lv.collapsedFor,
      includeSubdirs: lv.includeSubdirs,
      fallbackSort: lv.fallbackSort,
    },
    selection: { ids: [...sel.ids], focus: sel.focus, anchor: sel.anchor },
    scrollTop: useGridCtx.getState().scrollTop(),
    treeVisible: lv.treeVisible,
    metaReady: cat.metaReady,
  };
}

/**
 * 搜索会话开始：从文件夹进入时先暂存现场；从搜索根再进入（例如恢复还没完成就又搜了）沿用已有的暂存。
 * 模式先于 catalog.begin 改成 session：原地过滤的订阅在换根时只管 inPlace，不会再对搜索根重查。
 */
export function beginSearch(info: RootInfo, q: SearchQuery, counts: Counts | null, opts: { dup?: boolean } = {}): void {
  const search = useSearch.getState();
  const cur = useCatalog.getState().root;
  const stash = cur && !isSearchRoot(cur) ? takeStash(cur) : search.stash;
  search.setInPlace(null);
  search.setMode("session");
  search.setDup(opts.dup === true);
  search.setStash(stash);
  useListView.getState().resetForNewRoot(true);
  // 查重结果的分组固定为按组；排序不用相关度
  if (opts.dup) useListView.getState().setGroupBy("dup");
  useCatalog.getState().begin(info);
  search.setSession(counts ?? { pending: 0, offline: 0 }, info.generation);
  useListView.getState().setSearchSort(opts.dup ? null : scoreSortFor(q));
}

/**
 * 清空搜索、重开暂存的文件夹：条目随 begin(keep) 一起放回，扫描到的差异照常核对进来；
 * 列表选项在 begin 之前写回（不调 resetForNewRoot），选中在 begin 引起的“换目录清选中”之后写回，
 * 滚动位置交给 GridView 在第一次布局后写回。根的 focus 不用：恢复只选中定位，不进入单张视图。
 */
export function beginRestore(info: RootInfo, stash: Stash): void {
  const l = stash.list;
  useListView.setState({
    sort: l.sort, sortBeforeSearch: null, fallbackSort: l.fallbackSort, groupBy: l.groupBy,
    dirFilter: l.dirFilter, collapsed: l.collapsed, collapsedFor: l.collapsedFor,
    includeSubdirs: l.includeSubdirs, treeVisible: stash.treeVisible,
  });
  useCatalog.getState().begin(
    { ...info, name: stash.root.name, focus: null },
    { keep: true, entries: stash.entries, metaReady: stash.metaReady },
  );
  const has = (id: number | null) => id !== null && stash.entries.has(id);
  useSelection.getState().set({
    ids: new Set(stash.selection.ids.filter(has)),
    focus: has(stash.selection.focus) ? stash.selection.focus : null,
    anchor: has(stash.selection.anchor) ? stash.selection.anchor : null,
  });
  setPendingScroll(info.generation, stash.scrollTop);
  useSearch.getState().setStash(null);
}

/** 搜索会话中打开别的文件夹：丢弃暂存与搜索，照常打开（设计 9.2）。不在会话中时不动原地过滤。 */
export function discardSearchSession(): void {
  const s = useSearch.getState();
  if (s.stash === null && s.mode !== "session") return;
  s.clear();
  s.setStash(null);
}
