import type { FileId, WireEntry } from "../ipc/types";
import { naturalCompare } from "./naturalCompare";
import { dayKey, wallMs, type OffsetFn } from "./shotTime";

export interface ImageEntry {
  id: FileId; relPath: string;
  dir: string;      // 所在目录相对根的路径，根目录为 ""
  name: string;     // 文件名
  size: number; mtimeMs: number; width?: number; height?: number;
  shotMs?: number;  // 拍摄时间（墙上时间的毫秒数），读不到时缺省
}

/** 宽高都已知且为正：尺寸可以显示。 */
export function hasSize(e: ImageEntry): e is ImageEntry & { width: number; height: number } {
  return e.width !== undefined && e.height !== undefined && e.width > 0 && e.height > 0;
}

export function toImageEntry(w: WireEntry): ImageEntry {
  const i = w.relPath.lastIndexOf("/");
  return {
    id: w.id, relPath: w.relPath,
    dir: i < 0 ? "" : w.relPath.slice(0, i),
    name: i < 0 ? w.relPath : w.relPath.slice(i + 1),
    size: w.size, mtimeMs: w.mtimeMs,
  };
}

const segmentsOf = (p: string): string[] => (p === "" ? [] : p.split("/"));

function compareSegments(a: string[], b: string[]): number {
  const n = Math.min(a.length, b.length);
  for (let i = 0; i < n; i++) {
    const c = naturalCompare(a[i], b[i]);
    if (c !== 0) return c;
  }
  return a.length - b.length;
}

/** 逐段自然比较 "/" 分隔的路径：父目录排在子目录前，"" 最先。分组顺序与目录树顺序共用它。 */
export function comparePaths(a: string, b: string): number {
  return compareSegments(segmentsOf(a), segmentsOf(b));
}

/** 按 comparePaths 排序；每个路径只拆分一次。 */
function sortPaths(paths: string[]): string[] {
  const segs = new Map(paths.map((p) => [p, segmentsOf(p)] as const));
  return [...paths].sort((a, b) => compareSegments(segs.get(a)!, segs.get(b)!));
}

export type SortKey = "name" | "mtime" | "size" | "shotTime";
export type GroupBy = "dir" | "day";
export interface ListOptions {
  sort: SortKey;
  includeSubdirs: boolean;
  dirFilter: string | null;            // 目录树选中的目录；null 表示“全部图片”
  collapsed: ReadonlySet<string>;      // 折叠的分组（组键）
  groupBy: GroupBy;
  offset?: OffsetFn;                   // 换算当地时间用的偏移，测试注入；缺省取本机
}
/** key：按目录时是目录路径（根目录为 ""），按天时是 "YYYY-MM-DD"。 */
export interface Group { key: string; start: number; count: number; total: number }
export interface ImageList { ids: FileId[]; groups: Group[]; groupBy: GroupBy }

const byName = (a: ImageEntry, b: ImageEntry) => naturalCompare(a.name, b.name);

function comparator(sort: Exclude<SortKey, "shotTime">): (a: ImageEntry, b: ImageEntry) => number {
  switch (sort) {
    case "name": return byName;
    case "mtime": return (a, b) => b.mtimeMs - a.mtimeMs || byName(a, b);
    case "size": return (a, b) => b.size - a.size || byName(a, b);
  }
}

/** 按墙上时间降序，相同按文件名；每个条目的墙上时间只算一次。 */
function sortByShotTime(items: ImageEntry[], walls: Map<ImageEntry, number>, offset?: OffsetFn): void {
  for (const it of items) if (!walls.has(it)) walls.set(it, wallMs(it, offset));
  items.sort((a, b) => walls.get(b)! - walls.get(a)! || byName(a, b));
}

export function deriveList(entries: Iterable<ImageEntry>, opts: ListOptions): ImageList {
  const base = opts.dirFilter ?? "";
  const prefix = base + "/";
  const scoped: ImageEntry[] = [];
  for (const e of entries) {
    const inScope = opts.includeSubdirs
      ? base === "" || e.dir === base || e.dir.startsWith(prefix)
      : e.dir === base;
    if (inScope) scoped.push(e);
  }

  const walls = new Map<ImageEntry, number>();
  const buckets = new Map<string, ImageEntry[]>();
  const add = (key: string, e: ImageEntry) => {
    const list = buckets.get(key);
    if (list) list.push(e); else buckets.set(key, [e]);
  };
  let keys: string[];
  if (opts.groupBy === "day") {
    for (const e of scoped) {
      const w = wallMs(e, opts.offset);
      walls.set(e, w);
      add(dayKey(w), e);
    }
    keys = [...buckets.keys()].sort().reverse(); // "YYYY-MM-DD" 字典序即日期序，新的在前
  } else {
    for (const e of scoped) add(e.dir, e);
    keys = sortPaths([...buckets.keys()]);
  }

  const cmp = opts.sort === "shotTime" ? null : comparator(opts.sort);
  const ids: FileId[] = [];
  const groups: Group[] = [];
  for (const key of keys) {
    const items = buckets.get(key)!;
    const total = items.length;
    const collapsed = opts.collapsed.has(key);
    groups.push({ key, start: ids.length, count: collapsed ? 0 : total, total });
    if (!collapsed) {
      if (opts.groupBy === "day" || cmp === null) sortByShotTime(items, walls, opts.offset);
      else items.sort(cmp);
      for (const it of items) ids.push(it.id);
    }
  }
  return { ids, groups, groupBy: opts.groupBy };
}

export interface DirNode { dir: string; name: string; depth: number; count: number; total: number }

/** 所有含图片的目录及其祖先，按路径自然排序（深度优先）；不含根。count 为直属张数，total 含下级。 */
export function dirTree(entries: Iterable<ImageEntry>): DirNode[] {
  const nodes = new Map<string, DirNode>();
  for (const e of entries) {
    if (e.dir === "") continue;
    const parts = e.dir.split("/");
    for (let d = 0; d < parts.length; d++) {
      const dir = parts.slice(0, d + 1).join("/");
      let node = nodes.get(dir);
      if (!node) {
        node = { dir, name: parts[d], depth: d, count: 0, total: 0 };
        nodes.set(dir, node);
      }
      node.total++;
      if (d === parts.length - 1) node.count++;
    }
  }
  // 逐段比较，保证子目录紧跟父目录（深度优先）
  return sortPaths([...nodes.keys()]).map((dir) => nodes.get(dir)!);
}
