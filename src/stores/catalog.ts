import { create } from "zustand";
import type { CatalogEvent, FileId, RootInfo, WireEntry } from "../ipc/types";
import { useAnnots } from "./annots";
import { useLibrary } from "./library";
import { toImageEntry, type ImageEntry } from "../lib/deriveList";

export interface CatalogState {
  root: RootInfo | null;
  entries: Map<FileId, ImageEntry>;
  scanning: boolean;
  watchFailed: boolean;                 // 后端无法监听当前目录；begin、reset 时清除
  rootGone: boolean;                    // 根目录已被移走或删除；begin、reset 时清除
  version: number;                      // 每次 entries 变化加一（含尺寸补全），供格子占位比例用
  listVersion: number;                  // 仅在条目集合变化（begin/reset/非空批次/删除/改名）时加一，供列表与目录树派生缓存用
  /** 后端报来的目录（相对根、`/` 连接，含空文件夹）；目录树与图片条目合并显示。 */
  dirs: ReadonlySet<string>;
  /** 目录集合每变一次加一；begin 非 keep 与 reset 清空并加一。 */
  dirsVersion: number;
  /** 本地乐观加入目录（新建文件夹后立即显示），与随后到达的事件幂等。 */
  addDirs(rels: string[]): void;
  /** 本地乐观把目录 from（连同下级）换名为 to（改名文件夹的应答先于事件到达时用），与随后到达的事件幂等。 */
  renameDirs(from: string, to: string): void;
  /** 本次打开是从最近目录恢复的（root.focus 是上次看到的图片）：网格只选中并定位，不进入单张视图。 */
  restored: boolean;
  /** 拍摄时间已读完（后端发来 finished 的进度）；刷新（begin keep）时保持，换目录与 reset 时复位。 */
  metaReady: boolean;
  /** 读取进度；done 可能领先于尚未到达的 dims，不代表已到齐的条目数。 */
  metaProgress: { done: number; total: number } | null;
  /**
   * 进入扫描中。keep 为真（刷新）时保留现有条目，扫描结束时移除没有再出现的。
   * restored：本次打开是从最近目录恢复的；刷新（keep）不算恢复。
   * entries、metaReady（只与 keep 同用）：清空搜索时放回暂存的条目与“拍摄时间已读完”，再按 keep 核对扫描结果。
   */
  begin(root: RootInfo, opts?: { keep?: boolean; restored?: boolean; entries?: Map<FileId, ImageEntry>; metaReady?: boolean }): void;
  apply(e: CatalogEvent): void;         // generation 与 root 不符的事件直接丢弃
  reset(): void;
}

/** batch 里已存在、且大小或修改时间变了的 id（其缩略图需要重新生成）。 */
export function changedIds(entries: ReadonlyMap<FileId, ImageEntry>, batch: WireEntry[]): FileId[] {
  const ids: FileId[] = [];
  for (const w of batch) {
    const old = entries.get(w.id);
    if (old && (old.size !== w.size || old.mtimeMs !== w.mtimeMs)) ids.push(w.id);
  }
  return ids;
}

// keep 模式下尚未被新一轮扫描确认的 id；只在 begin/apply/reset 里读写，不进入状态。
// 因此可以就地修改而不产生新状态（全部未变的批次只从这里确认 id，不让订阅者重算）
let stale = new Set<FileId>();
// 同上，针对目录：keep 模式下尚未被新一轮扫描的 dirs 事件确认的目录
let staleDirs = new Set<string>();

export const useCatalog = create<CatalogState>((set) => ({
  root: null,
  entries: new Map(),
  scanning: false,
  watchFailed: false,
  rootGone: false,
  version: 0,
  listVersion: 0,
  dirs: new Set(),
  dirsVersion: 0,
  restored: false,
  metaReady: false,
  metaProgress: null,

  addDirs: (rels) =>
    set((s) => {
      const fresh = rels.filter((r) => r !== "" && !s.dirs.has(r));
      if (fresh.length === 0) return s;
      const dirs = new Set(s.dirs);
      for (const r of fresh) dirs.add(r);
      return { dirs, dirsVersion: s.dirsVersion + 1 };
    }),

  renameDirs: (from, to) =>
    set((s) => {
      if (from === "" || from === to) return s;
      const prefix = from + "/";
      let dirs: Set<string> | null = null;
      for (const d of s.dirs) {
        if (d !== from && !d.startsWith(prefix)) continue;
        dirs ??= new Set(s.dirs);
        dirs.delete(d);
        dirs.add(to + d.slice(from.length));
      }
      return dirs ? { dirs, dirsVersion: s.dirsVersion + 1 } : s;
    }),

  begin: (root, opts) => {
    // 标注与素材库归属跟着目录会话的代号走
    useAnnots.getState().begin(root.generation, opts?.keep);
    useLibrary.getState().begin(root.generation, opts?.keep);
    set((s) => {
      if (opts?.keep) {
        const entries = opts.entries ?? s.entries;
        const metaReady = opts.metaReady ?? s.metaReady;
        stale = new Set(entries.keys());
        staleDirs = new Set(s.dirs);
        // 读取未完时进度从头开始，免得旧数字先显示再倒退；已读完则两者都保留
        return {
          root, scanning: true, watchFailed: false, rootGone: false, restored: false, version: s.version + 1,
          metaReady,
          ...(metaReady ? {} : { metaProgress: null }),
          ...(opts.entries ? { entries, listVersion: s.listVersion + 1 } : {}),
        };
      }
      stale = new Set();
      staleDirs = new Set();
      return {
        root,
        dirs: new Set(),
        dirsVersion: s.dirsVersion + 1,
        entries: new Map(),
        scanning: true,
        watchFailed: false,
        rootGone: false,
        restored: opts?.restored === true,
        metaReady: false,
        metaProgress: null,
        version: s.version + 1,
        listVersion: s.listVersion + 1,
      };
    });
  },

  apply: (e) =>
    set((s) => {
      if (!s.root || e.generation !== s.root.generation) return s;
      switch (e.type) {
        case "batch": {
          // 刷新时大多数条目原样重发：没有新的、也没有变的就返回原状态，不让版本号递增
          let entries: Map<FileId, ImageEntry> | null = null;
          for (const w of e.entries) {
            stale.delete(w.id);
            const old = (entries ?? s.entries).get(w.id);
            const same = old && old.size === w.size && old.mtimeMs === w.mtimeMs;
            if (same && old.relPath === w.relPath) continue;
            const next = toImageEntry(w);
            entries ??= new Map(s.entries);
            // 大小与修改时间没变：沿用宽高与拍摄时间；变了就都清掉
            entries.set(
              w.id,
              same
                ? { ...next, ...(old.width !== undefined ? { width: old.width, height: old.height } : {}), shotMs: old.shotMs }
                : next,
            );
          }
          if (!entries) return s;
          return { entries, version: s.version + 1, listVersion: s.listVersion + 1 };
        }
        case "done": {
          const gone = [...stale].filter((id) => s.entries.has(id));
          stale = new Set();
          const goneDirs = [...staleDirs].filter((d) => s.dirs.has(d));
          staleDirs = new Set();
          const dirPart: Partial<CatalogState> = {};
          if (goneDirs.length > 0) {
            const dirs = new Set(s.dirs);
            for (const d of goneDirs) dirs.delete(d);
            dirPart.dirs = dirs;
            dirPart.dirsVersion = s.dirsVersion + 1;
          }
          if (gone.length === 0) return { scanning: false, ...dirPart };
          const entries = new Map(s.entries);
          for (const id of gone) entries.delete(id);
          return { scanning: false, ...dirPart, entries, version: s.version + 1, listVersion: s.listVersion + 1 };
        }
        case "dirs": {
          let dirs: Set<string> | null = null;
          for (const d of e.dirs) {
            staleDirs.delete(d);
            if (d === "" || s.dirs.has(d)) continue;
            dirs ??= new Set(s.dirs);
            dirs.add(d);
          }
          return dirs ? { dirs, dirsVersion: s.dirsVersion + 1 } : s;
        }
        case "dirsChanged": {
          let dirs: Set<string> | null = null;
          for (const d of e.removed) {
            staleDirs.delete(d);
            if (!(dirs ?? s.dirs).has(d)) continue;
            dirs ??= new Set(s.dirs);
            dirs.delete(d);
          }
          for (const d of e.added) {
            staleDirs.delete(d);
            if (d === "" || (dirs ?? s.dirs).has(d)) continue;
            dirs ??= new Set(s.dirs);
            dirs.add(d);
          }
          return dirs ? { dirs, dirsVersion: s.dirsVersion + 1 } : s;
        }
        case "dims": {
          let entries: Map<FileId, ImageEntry> | null = null;
          let listChanged = false;
          for (const { id, w, h, shot } of e.items) {
            const old = (entries ?? s.entries).get(id);
            if (!old) continue;
            entries ??= new Map(s.entries);
            // 有尺寸才写尺寸（只带拍摄时间的项不覆盖已有宽高）；shot 缺省就是“没有拍摄时间”的最新结论
            const next: ImageEntry = { ...old, shotMs: shot };
            if (w !== undefined && h !== undefined) {
              next.width = w;
              next.height = h;
            }
            if (s.metaReady && old.shotMs !== shot) listChanged = true;
            entries.set(id, next);
          }
          if (!entries) return s;
          return listChanged
            ? { entries, version: s.version + 1, listVersion: s.listVersion + 1 }
            : { entries, version: s.version + 1 };
        }
        case "metaProgress": {
          const p = s.metaProgress;
          if (e.finished === s.metaReady && p && p.done === e.done && p.total === e.total) return s;
          return { metaProgress: { done: e.done, total: e.total }, metaReady: s.metaReady || e.finished };
        }
        case "removed": {
          if (!e.ids.some((id) => s.entries.has(id))) return s;
          const entries = new Map(s.entries);
          for (const id of e.ids) {
            entries.delete(id);
            stale.delete(id);
          }
          return { entries, version: s.version + 1, listVersion: s.listVersion + 1 };
        }
        case "renamed": {
          let entries: Map<FileId, ImageEntry> | null = null;
          for (const { id, relPath } of e.items) {
            const old = (entries ?? s.entries).get(id);
            if (!old) continue;
            entries ??= new Map(s.entries);
            entries.set(id, { ...old, ...toImageEntry({ id, relPath, size: old.size, mtimeMs: old.mtimeMs }) });
          }
          if (!entries) return s;
          return { entries, version: s.version + 1, listVersion: s.listVersion + 1 };
        }
        case "watchFailed":
          return s.watchFailed ? s : { watchFailed: true };
        case "rootGone":
          return s.rootGone ? s : { rootGone: true };
        default:
          // 不认识的事件类型（后端新增的）：保持原状态，不能返回 undefined（zustand 会把整个状态替换掉）
          return s;
      }
    }),

  reset: () =>
    set((s) => {
      stale = new Set();
      staleDirs = new Set();
      return {
        root: null,
        dirs: new Set(),
        dirsVersion: s.dirsVersion + 1,
        entries: new Map(),
        scanning: false,
        watchFailed: false,
        rootGone: false,
        restored: false,
        metaReady: false,
        metaProgress: null,
        version: s.version + 1,
        listVersion: s.listVersion + 1,
      };
    }),
}));
