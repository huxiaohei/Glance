import type { RootLib } from "../ipc/types";

/** 目录在后端会被拒绝改动的原因：素材库的根、里面有素材库、默认库的收集箱（或其上级）。dir 是相对会话根的写法。 */
export type DirGuard = null | "library" | "containsLibrary" | "inbox";

export function dirGuard(dir: string, rootLibs: RootLib[], inboxRel: string | null): DirGuard {
  if (dir === "") return "library";
  if (rootLibs.some((l) => l.rel === dir)) return "library";
  if (rootLibs.some((l) => l.rel !== "" && l.rel.startsWith(dir + "/"))) return "containsLibrary";
  if (inboxRel !== null && (inboxRel === dir || inboxRel.startsWith(dir + "/"))) return "inbox";
  return null;
}
