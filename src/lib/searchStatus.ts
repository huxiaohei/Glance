import type { FileId, RootLib } from "../ipc/types";
import type { ImageEntry } from "./deriveList";
import { libraryOf } from "./libraryScope";

/** 结果里涉及几个素材库：每条结果的相对路径换成所属库，去重计数；不在任何库里的不算。 */
export function libsInvolved(ids: readonly FileId[], entries: Map<FileId, ImageEntry>, rootLibs: RootLib[]): number {
  if (rootLibs.length === 0) return 0;
  const seen = new Set<number>();
  for (const id of ids) {
    const e = entries.get(id);
    if (!e) continue;
    const lib = libraryOf(e.relPath, rootLibs);
    if (lib !== null) seen.add(lib);
  }
  return seen.size;
}

/** 当前搜索结果的“没建完索引”与“离线库”计数：原地过滤取 inPlace，搜索会话取 session。 */
export function searchCounts(s: { mode: string; inPlace: { pending: number; offline: number } | null; session: { pending: number; offline: number } | null }): { pending: number; offline: number } {
  const c = s.mode === "inPlace" ? s.inPlace : s.mode === "session" ? s.session : null;
  return { pending: c?.pending ?? 0, offline: c?.offline ?? 0 };
}
