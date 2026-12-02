import { searchQuery } from "../ipc/api";
import type { FileId, SearchQuery } from "../ipc/types";
import { clockNow, hasText, isEmpty, sameQuery } from "../lib/searchQuery";
import { useCatalog } from "../stores/catalog";
import { useListView } from "../stores/listView";
import { useSearch } from "../stores/search";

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
 * 范围是当前文件夹时的原地过滤（设计 9.1）；其他范围由搜索会话处理。防抖由调用方做。
 * `keep` 为真且查询与上一次相同时，把上次结果里仍在条目中的 id 并进新集合（粘住，设计 9.2）。
 */
export function runSearch(q: SearchQuery, opts: { keep?: boolean } = {}): void {
  if (q.scope.kind !== "folder" || isEmpty(q)) return;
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

/** Mod+R：按当前条件整份重算，粘住的图这时才离开（命令登记在后续任务）。 */
export function refreshSearch(): void {
  const s = useSearch.getState();
  if (s.mode === "inPlace") runSearch(s.query);
}

function schedule(full: boolean) {
  if (full) pendingFull = true;
  if (timer !== null) clearTimeout(timer);
  timer = setTimeout(() => {
    const s = useSearch.getState();
    const keep = !pendingFull;
    timer = null;
    pendingFull = false;
    if (s.mode === "inPlace" || (s.active && s.query.scope.kind === "folder")) runSearch(s.query, { keep });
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
    if (s.query === prev.query || s.query.scope.kind !== "folder") return;
    if (isEmpty(s.query)) {
      // 用户删光了文字与条件：同样回到没有过滤的状态
      if (s.mode === "inPlace") {
        s.setInPlace(null);
        s.setMode("idle");
      } else cancelPending();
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
  cancelPending();
  lastQuery = null;
  resultGen = null;
}
