import type { RootInfo } from "../ipc/types";

/** 根是不是搜索会话（kind 为 search，path 为空）。 */
export function isSearchRoot(root?: RootInfo | null): boolean {
  return root?.kind === "search";
}
