import { create } from "zustand";
import type { GroupBy, SortKey } from "../lib/deriveList";

export const CELL_MIN = 96, CELL_MAX = 320, CELL_DEFAULT = 160;

export interface ListViewState {
  sort: SortKey;
  groupBy: GroupBy;
  fallbackSort: Exclude<SortKey, "shotTime">;   // 最近一次不是拍摄时间的排序：拍摄时间读完前列表沿用它
  includeSubdirs: boolean;
  dirFilter: string | null;        // 目录树选中的目录；null 为“全部图片”
  collapsed: Set<string>;          // 折叠的分组（组键）
  collapsedFor: GroupBy;           // 折叠集合属于哪种分组
  cell: number;
  treeVisible: boolean;
  /** 侧栏两段（素材库、目录树）各自是否收起 */
  sidebarCollapsed: { libraries: boolean; tree: boolean };
  setSort(s: SortKey): void;
  setGroupBy(g: GroupBy): void;
  setIncludeSubdirs(v: boolean): void;
  setDirFilter(dir: string | null): void;
  toggleCollapsed(key: string, groupBy: GroupBy): void;
  toggleTree(): void;
  toggleSidebarSection(key: "libraries" | "tree"): void;
  setCell(px: number): void;       // 取整并夹到 [CELL_MIN, CELL_MAX]
  resetForNewRoot(includeSubdirs: boolean, sort?: SortKey): void;   // 清空筛选、折叠与分组方式，保留格子大小；sort 给出时一并设为新排序（最近目录恢复），省略则保留当前排序
}

export const useListView = create<ListViewState>((set) => ({
  sort: "name",
  groupBy: "dir",
  fallbackSort: "name",
  includeSubdirs: true,
  dirFilter: null,
  collapsed: new Set(),
  collapsedFor: "dir",
  cell: CELL_DEFAULT,
  treeVisible: true,
  sidebarCollapsed: { libraries: false, tree: false },

  setSort: (sort) => set(sort === "shotTime" ? { sort } : { sort, fallbackSort: sort }),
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
    const next = sort ?? s.sort;
    return {
      includeSubdirs, dirFilter: null, collapsed: new Set(), collapsedFor: "dir", groupBy: "dir",
      sort: next,
      // 新目录以拍摄时间排序打开时，读完之前按文件名显示
      fallbackSort: next === "shotTime" ? "name" : next,
    };
  }),
}));
