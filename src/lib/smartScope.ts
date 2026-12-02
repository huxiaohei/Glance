import type { LibraryInfo, RootInfo, RootLib, SearchQuery, SearchScope } from "../ipc/types";
import { isSearchRoot } from "./rootKind";

/** 路径统一成 `/` 分隔、去掉末尾分隔符，只用于判断前缀关系。 */
function norm(p: string): string {
  return p.replace(/\\/g, "/").replace(/\/+$/, "");
}

/** 当前根在某个素材库里（含根就是库根）：rootLibs 里有 rel 为空的一项。 */
function rootInLibrary(rootLibs: RootLib[]): RootLib | undefined {
  return rootLibs.find((l) => l.rel === "");
}

/**
 * “保存为智能文件夹”为什么不能用：`similar` 是带相似条件（参照图的编号或探针只在这次运行有效，存下来重启后会指向别的图）；
 * `outside` 是没有素材库参与，或范围是文件夹而根不在库里（设计 10.4 / 需求 7.2）；能保存时 null。
 */
export function saveBlock(query: SearchQuery, root: RootInfo | null, rootLibs: RootLib[]): "similar" | "outside" | null {
  if (query.similar) return "similar";
  if (!(rootLibs.length > 0 || isSearchRoot(root))) return "outside";
  return query.scope.kind !== "folder" || rootInLibrary(rootLibs) ? null : "outside";
}

/** “保存为智能文件夹”与“更新”能不能用（见 {@link saveBlock}）。 */
export function canSaveSmart(query: SearchQuery, root: RootInfo | null, rootLibs: RootLib[]): boolean {
  return saveBlock(query, root, rootLibs) === null;
}

/**
 * 保存时用的范围：全部素材库与指定库原样；文件夹范围换成 `{ lib, dir }`（dir 是根相对库根的目录，根就是库根时没有）。
 * 根不在库里（或路径对不上）时返回 null。
 */
export function saveScope(
  scope: SearchScope,
  root: RootInfo | null,
  rootLibs: RootLib[],
  libraries: LibraryInfo[],
): SearchScope | null {
  if (scope.kind !== "folder") return scope;
  const hit = rootInLibrary(rootLibs);
  const lib = hit && libraries.find((l) => l.id === hit.id);
  if (!hit || !lib || !root) return null;
  const base = norm(lib.path);
  const here = norm(root.path);
  if (here === base) return { kind: "lib", id: hit.id };
  if (!here.startsWith(base + "/")) return null;
  return { kind: "lib", id: hit.id, dir: here.slice(base.length + 1) };
}
