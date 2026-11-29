import type { GroupBy, SortKey } from "./deriveList";

/** 排序与分组是否要用到拍摄时间。 */
export function needsShotTime(sort: SortKey, groupBy: GroupBy): boolean {
  return sort === "shotTime" || groupBy === "day";
}

/**
 * 实际用来派生列表的排序与分组：拍摄时间读完之前，列表沿用 fallbackSort 与按目录分组，
 * 读完那一刻一次切到用户选的；用户选的 sort、groupBy 本身不被改写。
 */
export function effectiveListing(a: {
  sort: SortKey;
  groupBy: GroupBy;
  fallbackSort: Exclude<SortKey, "shotTime">;
  metaReady: boolean;
}): { sort: SortKey; groupBy: GroupBy } {
  if (a.metaReady) return { sort: a.groupBy === "day" ? "shotTime" : a.sort, groupBy: a.groupBy };
  return { sort: a.sort === "shotTime" ? a.fallbackSort : a.sort, groupBy: "dir" };
}
