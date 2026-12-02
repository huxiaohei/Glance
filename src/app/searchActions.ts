import { t } from "../i18n";
import { searchQuery, searchUpdate } from "../ipc/api";
import type { FileId, SearchQuery } from "../ipc/types";
import { isSearchRoot } from "../lib/rootKind";
import { clockNow, hasText, isEmpty, sameQuery } from "../lib/searchQuery";
import { useCatalog } from "../stores/catalog";
import { useListView } from "../stores/listView";
import { useSearch } from "../stores/search";
import { openFolder, openSearchSession } from "./openFolder";
import { scoreSortFor } from "./searchStash";

/** 重查的防抖（设计 9.1）。 */
export const REQUERY_MS = 300;

let seq = 0;
let timer: ReturnType<typeof setTimeout> | null = null;
/** 待发的重查里有用户改查询：整份重算，否则按粘住规则合并。 */
let pendingFull = false;
let lastQuery: SearchQuery | null = null;
/** 当前 inPlace 结果属于哪个目录会话；粘住不跨会话（FileId 全进程通用，换根后同路径的 id 不变）。 */
let resultGen: number | null = null;

function cancelPending() {
  if (timer !== null) clearTimeout(timer);
  timer = null;
  pendingFull = false;
}

/** 回到没有原地过滤的状态：作废在途与待发的请求，排序复原。 */
function stopInPlace() {
  seq++;
  cancelPending();
  lastQuery = null;
  resultGen = null;
  useListView.getState().setSearchSort(null);
}

/**
 * 范围是当前文件夹时的原地过滤（设计 9.1）；范围是素材库（all / lib）时改走搜索会话（enterSession）。防抖由调用方做。
 * `keep` 为真且查询与上一次相同时，把上次结果里仍在条目中的 id 并进新集合（粘住，设计 9.2）。
 * 搜索会话中把范围换回当前文件夹：先回到暂存的文件夹，再在那里原地过滤。
 */
export function runSearch(q: SearchQuery, opts: { keep?: boolean } = {}): void {
  if (isEmpty(q)) return;
  if (q.scope.kind !== "folder") {
    cancelPending();
    void enterSession(q, t("search.sessionName"));
    return;
  }
  if (inSession()) {
    cancelPending();
    void clearSearch({ then: q });
    return;
  }
  cancelPending();
  const generation = useCatalog.getState().root?.generation;
  if (generation === undefined) return;
  const keep = !!opts.keep && lastQuery !== null && sameQuery(lastQuery, q) && resultGen === generation;
  lastQuery = q;
  const mine = ++seq;

  const search = useSearch.getState();
  if (search.mode !== "inPlace") search.setMode("inPlace");
  const list = useListView.getState();
  if (hasText(q)) list.setSearchSort("relevance");
  else if (list.sort === "relevance") list.setSearchSort(null);

  searchQuery(q, clockNow(), generation)
    .then((res) => {
      if (mine !== seq || useCatalog.getState().root?.generation !== generation) return;
      const ids = new Set<FileId>();
      const score = new Map<FileId, number>();
      for (const it of res.items) {
        ids.add(it.id);
        score.set(it.id, it.score);
      }
      if (keep) {
        const prev = useSearch.getState().inPlace;
        const entries = useCatalog.getState().entries;
        if (prev) {
          for (const id of prev.ids) {
            if (ids.has(id) || !entries.has(id)) continue;
            ids.add(id);
            score.set(id, prev.score.get(id) ?? 0);
          }
        }
      }
      resultGen = generation;
      useSearch.getState().setInPlace({ ids, score, pending: res.pending, offline: res.offline });
    })
    .catch(() => {
      if (mine !== seq || useCatalog.getState().root?.generation !== generation) return;
      // 失败：保留本会话里上一次的结果；没有就落成明确的空结果，inPlace 在原地过滤中不为 null
      const st = useSearch.getState();
      if (st.inPlace && resultGen === generation) return;
      resultGen = generation;
      st.setInPlace({ ids: new Set(), score: new Map(), pending: 0, offline: 0 });
    });
}

/** Mod+R：按当前条件整份重算，粘住的图这时才离开（原地过滤重查；搜索会话发 searchUpdate(refresh)）。 */
export async function refreshSearch(): Promise<void> {
  const s = useSearch.getState();
  if (s.mode === "inPlace") runSearch(s.query);
  else if (inSession()) await updateSession(s.query, true);
}

/** 当前是搜索会话：模式是 session 且根是搜索根。 */
function inSession(): boolean {
  return useSearch.getState().mode === "session" && isSearchRoot(useCatalog.getState().root);
}

/** 会话内换查询或刷新的序号：只采用最近一次的计数。 */
let updateSeq = 0;

/** 同一会话换查询（refresh 为假）或刷新：后端发增量，不重开会话；失败保留上次的结果与计数。 */
async function updateSession(q: SearchQuery, refresh: boolean): Promise<void> {
  const generation = useCatalog.getState().root!.generation;
  const mine = ++updateSeq;
  const sort = scoreSortFor(q);
  useListView.getState().setSearchSort(sort);
  try {
    const counts = await searchUpdate(generation, q, clockNow(), refresh);
    if (mine !== updateSeq || useCatalog.getState().root?.generation !== generation) return;
    useSearch.getState().setSession(counts, generation);
  } catch {
    // 被取代或会话已换：保留上次的结果
  }
}

/**
 * 素材库范围的搜索（设计 9.2）：不在会话中时打开搜索会话（begin 时暂存当前文件夹的现场）；
 * 已在会话中则 searchUpdate，网格不闪。name 是搜索根的显示名（智能文件夹名等）。
 */
export async function enterSession(q: SearchQuery, name: string): Promise<void> {
  if (inSession()) return updateSession(q, false);
  // 原地过滤的在途与待发请求作废；结果与排序在会话 begin 时清掉
  seq++;
  cancelPending();
  await openSearchSession(q, name);
}

/**
 * 清空搜索（Esc、清除按钮、侧栏点别处）：清仓库、收起筛选条；原地过滤同时复原排序；
 * 搜索会话则重开暂存的文件夹并恢复现场（openFolder 的 stash）。暂存的文件夹打不开了就回到启动页。
 * then：恢复之后改用这个查询（会话中把范围换回当前文件夹时，在恢复的文件夹里原地过滤）。
 * keepBar：筛选条不收起（会话中删光查询时，用户还在搜索框里）。
 */
export async function clearSearch(opts: { then?: SearchQuery; keepBar?: boolean } = {}): Promise<void> {
  const s = useSearch.getState();
  const stash = s.stash;
  if (s.mode === "inPlace") stopInPlace();
  s.clear();
  if (opts.keepBar) s.openBar();
  if (!isSearchRoot(useCatalog.getState().root)) {
    s.setStash(null);
    return;
  }
  if (!stash) {
    useCatalog.getState().reset();
    return;
  }
  const error = await openFolder(stash.root.path, stash.root.recursive, { stash });
  if (error && useSearch.getState().stash === stash && isSearchRoot(useCatalog.getState().root)) {
    useSearch.getState().setStash(null);
    useCatalog.getState().reset();
    return;
  }
  if (opts.then && useSearch.getState().stash === null && !isSearchRoot(useCatalog.getState().root)) {
    useSearch.getState().setQuery(opts.then);
  }
}

function schedule(full: boolean) {
  if (full) pendingFull = true;
  if (timer !== null) clearTimeout(timer);
  timer = setTimeout(() => {
    const s = useSearch.getState();
    const keep = !pendingFull;
    timer = null;
    pendingFull = false;
    if (s.mode === "inPlace" || s.active) runSearch(s.query, { keep });
  }, REQUERY_MS);
}

/** 后端 `changed`（索引变化）：原地过滤中才重查。 */
export function onSearchChanged(): void {
  if (useSearch.getState().mode === "inPlace") schedule(false);
}

/** 订阅查询变化与条目集合变化。返回取消函数。 */
export function startInPlaceSync(): () => void {
  const offSearch = useSearch.subscribe((s, prev) => {
    // clear() 等把模式带离原地过滤：作废在途请求并复原排序
    if (prev.mode === "inPlace" && s.mode !== "inPlace") {
      stopInPlace();
      return;
    }
    if (s.query === prev.query) return;
    if (isEmpty(s.query)) {
      // 用户删光了文字与条件：同样回到没有过滤的状态；搜索会话则回到暂存的文件夹（筛选条留着）
      cancelPending();
      if (s.mode === "inPlace") {
        s.setInPlace(null);
        s.setMode("idle");
      } else if (inSession()) void clearSearch({ keepBar: true });
      return;
    }
    if (!sameQuery(prev.query, s.query)) schedule(true);
  });
  const offCatalog = useCatalog.subscribe((s, prev) => {
    if (s.root?.generation !== prev.root?.generation) {
      // 换根：旧结果立即作废（不留在新条目上闪现），整份重查
      if (useSearch.getState().mode !== "inPlace") return;
      seq++;
      resultGen = null;
      useSearch.getState().setInPlace({ ids: new Set(), score: new Map(), pending: 0, offline: 0 });
      schedule(true);
      return;
    }
    if (s.listVersion !== prev.listVersion) onSearchChanged();
  });
  return () => {
    offSearch();
    offCatalog();
    cancelPending();
  };
}

/** 测试用：复位模块内的状态。 */
export function resetSearchActions(): void {
  seq++;
  updateSeq++;
  cancelPending();
  lastQuery = null;
  resultGen = null;
}
