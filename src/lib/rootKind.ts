import type { RootInfo } from "../ipc/types";

/** 根是不是搜索会话（kind 为 search，path 为空）。 */
export function isSearchRoot(root?: RootInfo | null): boolean {
  return root?.kind === "search";
}

/**
 * 暂存里记下的进入搜索前的根目录。`Stash` 的完整形状由 Task 27 定义，这里只认 `{ root: RootInfo }`，
 * 对 unknown 安全：形状不对就返回 null。
 */
export function stashedRoot(stash: unknown): RootInfo | null {
  if (typeof stash !== "object" || stash === null || !("root" in stash)) return null;
  const root = (stash as { root: unknown }).root;
  return typeof root === "object" && root !== null && "name" in root ? (root as RootInfo) : null;
}
