import type { ListGroupBy, ListSortKey, SortKey } from "./deriveList";

/** 排序与分组是否要用到拍摄时间。 */
export function needsShotTime(sort: ListSortKey, groupBy: ListGroupBy): boolean {
  return sort === "shotTime" || groupBy === "day";
}

/**
 * 实际用来派生列表的排序与分组：拍摄时间读完之前，列表沿用 fallbackSort 与按目录分组，
 * 读完那一刻一次切到用户选的；用户选的 sort、groupBy 本身不被改写。
 * 相关度 / 相似度排序与“不分组”“按组”不依赖拍摄时间，任何时候原样生效。
 */
export function effectiveListing(a: {
  sort: ListSortKey;
  groupBy: ListGroupBy;
  fallbackSort: Exclude<SortKey, "shotTime">;
  metaReady: boolean;
}): { sort: ListSortKey; groupBy: ListGroupBy } {
  if (a.metaReady) return { sort: a.groupBy === "day" ? "shotTime" : a.sort, groupBy: a.groupBy };
  return { sort: a.sort === "shotTime" ? a.fallbackSort : a.sort, groupBy: a.groupBy === "day" ? "dir" : a.groupBy };
}
