import type { RootLib } from "../ipc/types";

/** 相对会话根的路径属于哪个素材库；不属于任何库为 null。rel 为 "" 命中一切，否则要求 relPath 以 rel + "/" 开头。 */
export function libraryOf(relPath: string, rootLibs: RootLib[]): number | null {
  for (const l of rootLibs) {
    if (l.rel === "" || relPath.startsWith(l.rel + "/")) return l.id;
  }
  return null;
}
