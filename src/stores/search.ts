import { create } from "zustand";
import type { FileId, SearchEvent, SearchQuery } from "../ipc/types";
import { emptyQuery, isEmpty } from "../lib/searchQuery";

/** 进入搜索会话前的网格现场，由 searchActions 保存与恢复（Task 27 定义形状）。 */
export type Stash = unknown;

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

  setQuery(q: SearchQuery): void;
  openBar(): void;
  /** 复位查询（保留范围）、收起筛选条、清掉结果与编辑状态；暂存留给 searchActions 恢复。 */
  clear(): void;
  setMode(m: SearchMode): void;
  setInPlace(r: InPlace | null): void;
  setSession(c: Counts | null, generation?: number | null): void;
  setStash(s: Stash | null): void;
  setEditingSmart(id: number | null): void;
  setProgress(p: Progress | null): void;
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
};

export const useSearch = create<SearchState>((set) => ({
  ...initial,
  setQuery: (query) => set((s) => {
    const active = !isEmpty(query);
    return { query, active, barOpen: s.barOpen || active };
  }),
  openBar: () => set({ barOpen: true }),
  clear: () => set((s) => ({
    query: emptyQuery(s.query.scope),
    active: false,
    barOpen: false,
    mode: "idle",
    inPlace: null,
    session: null,
    sessionGen: null,
    editingSmart: null,
  })),
  setMode: (mode) => set({ mode }),
  setInPlace: (inPlace) => set({ inPlace }),
  setSession: (session, generation = null) => set({ session, sessionGen: session ? generation : null }),
  setStash: (stash) => set({ stash }),
  setEditingSmart: (editingSmart) => set({ editingSmart }),
  setProgress: (progress) => set({ progress }),
  apply: (e) => set((s) => {
    switch (e.type) {
      case "progress":
        return { progress: e.done >= e.total ? null : { done: e.done, total: e.total } };
      case "sessionCounts":
        return s.session && s.sessionGen === e.generation
          ? { session: { pending: e.pending, offline: e.offline } }
          : s;
      case "dupProgress":
        return { dupProgress: { done: e.done, total: e.total } };
      default:
        return s;
    }
  }),
  reset: () => set({ ...initial }),
}));
