import { create } from "zustand";
import type { FileId, RootInfo, SearchEvent, SearchQuery } from "../ipc/types";
import type { ImageEntry, ListGroupBy, SortKey } from "../lib/deriveList";
import { emptyQuery, isEmpty } from "../lib/searchQuery";

/**
 * 进入搜索会话前的网格现场（设计 9.2），由 app/searchStash 保存、清空搜索时恢复。
 * list.sort 不会是相关度 / 相似度（搜索专用的排序在暂存时换回原排序）。
 * metaReady：拍摄时间当时是否已读完，恢复时沿用，免得按拍摄时间排序的列表先按文件名显示再重排。
 */
export interface Stash {
  root: RootInfo;
  entries: Map<FileId, ImageEntry>;
  list: {
    sort: SortKey;
    groupBy: ListGroupBy;
    dirFilter: string | null;
    collapsed: Set<string>;
    collapsedFor: ListGroupBy;
    includeSubdirs: boolean;
    fallbackSort: Exclude<SortKey, "shotTime">;
  };
  selection: { ids: FileId[]; focus: FileId | null; anchor: FileId | null };
  scrollTop: number;
  treeVisible: boolean;
  metaReady: boolean;
}

export interface InPlace { ids: Set<FileId>; score: Map<FileId, number>; pending: number; offline: number }
export interface Counts { pending: number; offline: number }
export interface Progress { done: number; total: number }

/** idle：没有搜索；inPlace：在当前目录会话里过滤；session：搜索会话（素材库范围）。 */
export type SearchMode = "idle" | "inPlace" | "session";

export interface SearchState {
  query: SearchQuery;
  /** 有文字或条件（搜索中）。 */
  active: boolean;
  barOpen: boolean;
  mode: SearchMode;
  inPlace: InPlace | null;
  session: Counts | null;
  /** session 对应的目录会话代号，sessionCounts 事件按它丢弃别的会话的计数。 */
  sessionGen: number | null;
  stash: Stash | null;
  /** 正在编辑的智能文件夹 id。 */
  editingSmart: number | null;
  /** 建索引进度；建完为 null。与查询无关，clear 不动它。 */
  progress: Progress | null;
  dupProgress: Progress | null;
  /** 本前端发起的查重正在算：只有这时才采用 dupProgress 事件（事件不带会话代号）。 */
  dupRunning: boolean;
  /** 当前搜索会话是查重结果（一次快照，不随查询重算）。 */
  dup: boolean;

  setQuery(q: SearchQuery): void;
  openBar(): void;
  closeBar(): void;
  /**
   * 复位查询（保留范围）、收起筛选条、清掉结果与编辑状态；暂存留给 searchActions 恢复。
   * keepQuery：查询不动（会话中把范围换回当前文件夹，恢复后接着用它）；keepBar：筛选条不收起。
   */
  clear(opts?: { keepQuery?: boolean; keepBar?: boolean }): void;
  setMode(m: SearchMode): void;
  setInPlace(r: InPlace | null): void;
  setSession(c: Counts | null, generation: number | null): void;
  setStash(s: Stash | null): void;
  setEditingSmart(id: number | null): void;
  setProgress(p: Progress | null): void;
  /** 查重开始或结束；结束时清掉进度。 */
  setDupRunning(v: boolean): void;
  setDup(v: boolean): void;
  apply(e: SearchEvent): void;
  /** 测试与整体复位用：回到初始状态。 */
  reset(): void;
}

const initial = {
  query: emptyQuery({ kind: "folder" }),
  active: false,
  barOpen: false,
  mode: "idle" as SearchMode,
  inPlace: null,
  session: null,
  sessionGen: null,
  stash: null,
  editingSmart: null,
  progress: null,
  dupProgress: null,
  dupRunning: false,
  dup: false,
};

export const useSearch = create<SearchState>((set) => ({
  ...initial,
  setQuery: (query) => set((s) => {
    const active = !isEmpty(query);
    return { query, active, barOpen: s.barOpen || active };
  }),
  openBar: () => set({ barOpen: true }),
  closeBar: () => set({ barOpen: false }),
  clear: (opts) => set((s) => ({
    ...(opts?.keepQuery ? {} : { query: emptyQuery(s.query.scope), active: false }),
    barOpen: opts?.keepBar ? s.barOpen : false,
    mode: "idle",
    inPlace: null,
    session: null,
    sessionGen: null,
    editingSmart: null,
    dup: false,
  })),
  setMode: (mode) => set({ mode }),
  setInPlace: (inPlace) => set({ inPlace }),
  setSession: (session, generation) => set({ session, sessionGen: session ? generation : null }),
  setStash: (stash) => set({ stash }),
  setEditingSmart: (editingSmart) => set({ editingSmart }),
  setProgress: (progress) => set({ progress }),
  setDupRunning: (dupRunning) => set(dupRunning ? { dupRunning } : { dupRunning, dupProgress: null }),
  setDup: (dup) => set({ dup }),
  apply: (e) => set((s) => {
    switch (e.type) {
      case "progress":
        return { progress: e.done >= e.total ? null : { done: e.done, total: e.total } };
      case "sessionCounts":
        return s.session && s.sessionGen === e.generation
          ? { session: { pending: e.pending, offline: e.offline } }
          : s;
      case "dupProgress":
        return s.dupRunning ? { dupProgress: { done: e.done, total: e.total } } : s;
      default:
        return s;
    }
  }),
  reset: () => set({ ...initial }),
}));

/** 搜索进行中：有文字或条件，或正在原地过滤 / 搜索会话。 */
export function searchRunning(): boolean {
  const s = useSearch.getState();
  return s.active || s.mode !== "idle";
}
