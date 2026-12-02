import { create } from "zustand";
import { isScoreSort, type ListGroupBy, type ListSortKey, type SortKey } from "../lib/deriveList";

export const CELL_MIN = 96, CELL_MAX = 320, CELL_DEFAULT = 160;

export interface ListViewState {
  sort: ListSortKey;
  groupBy: ListGroupBy;
  sortBeforeSearch: SortKey | null;   // 搜索改了排序时记下的原排序；null 表示没有进入搜索排序
  fallbackSort: Exclude<SortKey, "shotTime">;   // 最近一次不是拍摄时间的排序：拍摄时间读完前列表沿用它
  includeSubdirs: boolean;
  dirFilter: string | null;        // 目录树选中的目录；null 为“全部图片”
  collapsed: Set<string>;          // 折叠的分组（组键）
  collapsedFor: ListGroupBy;           // 折叠集合属于哪种分组
  cell: number;
  treeVisible: boolean;
  /** 侧栏两段（素材库、目录树）各自是否收起 */
  sidebarCollapsed: { libraries: boolean; smart: boolean; tags: boolean; tree: boolean };
  setSort(s: ListSortKey): void;
  /** 搜索会话里切到相关度 / 相似度（首次记下原排序）；null 恢复原排序。 */
  setSearchSort(kind: "relevance" | "similarity" | null): void;
  setGroupBy(g: ListGroupBy): void;
  setIncludeSubdirs(v: boolean): void;
  setDirFilter(dir: string | null): void;
  toggleCollapsed(key: string, groupBy: ListGroupBy): void;
  toggleTree(): void;
  toggleSidebarSection(key: "libraries" | "smart" | "tags" | "tree"): void;
  setCell(px: number): void;       // 取整并夹到 [CELL_MIN, CELL_MAX]
  resetForNewRoot(includeSubdirs: boolean, sort?: ListSortKey): void;   // 清空筛选、折叠与分组方式，保留格子大小；sort 给出时一并设为新排序（最近目录恢复），省略则保留当前排序
}

export const useListView = create<ListViewState>((set) => ({
  sort: "name",
  groupBy: "dir",
  sortBeforeSearch: null,
  fallbackSort: "name",
  includeSubdirs: true,
  dirFilter: null,
  collapsed: new Set(),
  collapsedFor: "dir",
  cell: CELL_DEFAULT,
  treeVisible: true,
  sidebarCollapsed: { libraries: false, smart: false, tags: false, tree: false },

  // 用户自己选了排序，就不再有“搜索前的排序”可恢复
  setSort: (sort) => set(
    sort === "shotTime" || isScoreSort(sort) ? { sort, sortBeforeSearch: null } : { sort, fallbackSort: sort, sortBeforeSearch: null }),
  setSearchSort: (kind) => set((s) => {
    if (kind !== null) {
      const before = s.sortBeforeSearch ?? (isScoreSort(s.sort) ? null : s.sort);
      return { sort: kind, sortBeforeSearch: before };
    }
    return s.sortBeforeSearch === null ? {} : { sort: s.sortBeforeSearch, sortBeforeSearch: null };
  }),
  setGroupBy: (groupBy) => set({ groupBy }),
  setIncludeSubdirs: (includeSubdirs) => set({ includeSubdirs }),
  setDirFilter: (dirFilter) => set({ dirFilter }),
  toggleCollapsed: (key, groupBy) =>
    set((s) => {
      // 折叠集合属于另一种分组时，组键毫无关系：先清空
      const collapsed = new Set(groupBy === s.collapsedFor ? s.collapsed : []);
      if (!collapsed.delete(key)) collapsed.add(key);
      return { collapsed, collapsedFor: groupBy };
    }),
  toggleTree: () => set((s) => ({ treeVisible: !s.treeVisible })),
  toggleSidebarSection: (key) => set((s) => ({ sidebarCollapsed: { ...s.sidebarCollapsed, [key]: !s.sidebarCollapsed[key] } })),
  setCell: (px) => set({ cell: Math.min(CELL_MAX, Math.max(CELL_MIN, Math.round(px))) }),
  resetForNewRoot: (includeSubdirs, sort) => set((s) => {
    // 搜索专用的排序不带进新目录
    const asked = sort ?? s.sort;
    const next: SortKey = isScoreSort(asked) ? (s.sortBeforeSearch ?? "name") : asked;
    return {
      sortBeforeSearch: null,
      includeSubdirs, dirFilter: null, collapsed: new Set(), collapsedFor: "dir", groupBy: "dir",
      sort: next,
      // 新目录以拍摄时间排序打开时，读完之前按文件名显示
      fallbackSort: next === "shotTime" ? "name" : next,
    };
  }),
}));
