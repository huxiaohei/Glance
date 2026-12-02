import { t } from "../i18n";
import { showToast } from "../stores/toast";
import { searchQuery, searchUpdate } from "../ipc/api";
import type { ColorCond, DupMode, FileId, LibraryId, OpenErrorCode, ProbeError, ProbeOk, RootInfo, SearchQuery, SearchScope, SimilarCond, SmartFolder } from "../ipc/types";
import { isSearchRoot } from "../lib/rootKind";
import { clockNow, defaultScope, emptyQuery, hasText, isEmpty, sameQuery, setCond } from "../lib/searchQuery";
import { useCatalog } from "../stores/catalog";
import { useLibrary } from "../stores/library";
import { useListView } from "../stores/listView";
import { useSearch } from "../stores/search";
import { useSelection } from "../stores/selection";
import { DEFAULT_CLOSENESS, DEFAULT_MIN_SHARE, MAX_COLORS } from "./colorCond";
import { cancelDupRun, endDupRun, startDupRun } from "./dupRun";
import { startDupToast } from "./dupToast";
import { openDupSession, openFolder, openSearchSession } from "./openFolder";
import { getImageList } from "./useImageList";
import { scoreSortFor } from "./searchStash";

/** 重查的防抖（设计 9.1）：只用于索引变化与条目变化触发的重查；用户改查询不再叠加（搜索框自己有 150 ms）。 */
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
  cancelDupRun();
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
  const root = useCatalog.getState().root;
  // 搜索根上不做原地过滤：恢复暂存的文件夹还没完成，恢复后由 clearSearch 接着查
  if (!root || isSearchRoot(root)) return;
  const generation = root.generation;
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
  // 查重结果是快照，没有查询可重算
  if (s.dup && s.mode === "session") return;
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

/** 在途的进入（openSearchSession 与失败后的收尾）；清空搜索要等它结束再决定恢复不恢复。 */
let entering: Promise<void> | null = null;
/** searchActions 自己在复位搜索仓库：查询订阅不对这次“删光查询”再作反应。 */
let resetting = false;

/** 原地过滤收尾并复位搜索仓库（clear 的两个选项见仓库）。 */
function resetSearch(opts: { keepQuery?: boolean; keepBar?: boolean } = {}): void {
  resetting = true;
  try {
    const s = useSearch.getState();
    if (s.mode === "inPlace") stopInPlace();
    s.clear(opts);
  } finally {
    resetting = false;
  }
}

/**
 * 素材库范围的搜索（设计 9.2）：不在会话中时打开搜索会话（begin 时暂存当前文件夹的现场）；
 * 已在会话中则 searchUpdate，网格不闪。name 是搜索根的显示名（智能文件夹名等）。
 */
export async function enterSession(q: SearchQuery, name: string, opts: { reopen?: boolean } = {}): Promise<void> {
  // reopen：会话中也重新打开（换搜索根的名字），暂存沿用
  // 查重结果是一次快照，不接受会话内换查询：当作重新打开，换成普通搜索会话
  if (inSession() && !opts.reopen && !useSearch.getState().dup) return updateSession(q, false);
  // 原地过滤的在途与待发请求作废；结果与排序在会话 begin 时清掉
  seq++;
  cancelPending();
  const p = openAndSettle(q, name);
  entering = p;
  try {
    await p;
  } finally {
    if (entering === p) entering = null;
  }
}

/**
 * 打开智能文件夹（侧栏点击、“编辑条件”）：以它的名字进入搜索会话，查询放进仓库、记为正在编辑。
 * 查询订阅在这期间不作反应（这里自己进入，免得重复请求）；已在会话里也重新打开，搜索根的名字才跟着换。
 */
export async function openSmartFolder(f: SmartFolder): Promise<void> {
  resetting = true;
  try {
    const s = useSearch.getState();
    s.setQuery(f.query);
    s.setEditingSmart(f.id);
  } finally {
    resetting = false;
  }
  await enterSession(f.query, f.name, { reopen: true });
}

async function openAndSettle(q: SearchQuery, name: string): Promise<void> {
  const res = await openSearchSession(q, name);
  if (!res.superseded && res.error) await enterFailed(res.error);
}

/**
 * 查找重复图片（设计 10.6）：与 enterSession 一样先作废原地过滤、暂存当前文件夹（begin 时），
 * 只是结果来自 searchDup：分组固定按组，进度提示条带“取消”，进入后默认选中每组除第一张外的全部。
 * 取消或被取代不开会话也不提示；失败走 enterFailed。
 */
export async function enterDupSession(lib: LibraryId, mode: DupMode): Promise<void> {
  // 不发 searchDupCancel：后端 DupState::begin 自己会取消上一次，先发取消反而可能晚于新的 begin 把新的杀掉；
  // startDupRun 换了运行号，旧运行的收尾与进度不再生效，旧结果由打开序号判为被取代
  seq++;
  cancelPending();
  const run = startDupRun();
  const toast = startDupToast();
  const p = (async () => {
    const res = await openDupSession(lib, mode, t(mode === "exact" ? "dup.session.exact" : "dup.session.near"), emptyQuery({ kind: "folder" }));
    if (res.superseded) return;
    if (res.error) await enterFailed(res.error);
    else {
      clearQueryForDup();
      preselectExtras();
    }
  })();
  entering = p;
  try {
    await p;
  } finally {
    if (entering === p) entering = null;
    toast.stop();
    endDupRun(run);
  }
}

/** 查重会话是快照，不属于任何查询：清掉进入前留下的查询与筛选条（resetting 保护，订阅不当作“用户删光查询”）。 */
function clearQueryForDup(): void {
  resetting = true;
  try {
    const s = useSearch.getState();
    useSearch.setState({ query: emptyQuery(s.query.scope), active: false, barOpen: false, editingSmart: null });
  } finally {
    resetting = false;
  }
}

/**
 * 查重结果到齐（扫描结束且尺寸读完，组内“第一张”才定下来）后选中每组除第一张外的全部；只选一次，
 * 换了会话就放弃。组里的第一张是要保留的那张（像素最多），其余默认待删。
 */
function preselectExtras(): void {
  const generation = useCatalog.getState().root?.generation;
  let off = () => {};
  const check = (): void => {
    const c = useCatalog.getState();
    if (c.root?.generation !== generation) return off();
    if (c.scanning || !c.metaReady) return;
    off();
    const list = getImageList();
    const ids = new Set<FileId>();
    for (const g of list.groups) {
      if (g.key === "") continue;
      for (const id of list.ids.slice(g.start + 1, g.start + g.count)) ids.add(id);
    }
    useSelection.getState().set({ ids, focus: null, anchor: null });
  };
  off = useCatalog.subscribe(check);
  check();
}

/**
 * 进入失败（不是被取代）：提示，复位搜索。后端在 Sessions::begin 之前就拒绝（notFound：范围不对）时
 * 原目录会话还在，网格照旧；之后才失败时原目录会话已被取消，重开网格正显示的文件夹：
 * 是搜索根就恢复暂存，是文件夹就按刷新重开（条目、列表选项、选中都保留）。
 */
async function enterFailed(code: OpenErrorCode): Promise<void> {
  showToast({ text: t("search.openFailed") });
  resetSearch();
  const root = useCatalog.getState().root;
  if (isSearchRoot(root)) await restoreStash({});
  else if (root && code !== "notFound") await openFolder(root.path, root.recursive, { keepView: true });
}

/**
 * 清空搜索（Esc、清除按钮、侧栏点别处）：清仓库、收起筛选条；原地过滤同时复原排序；
 * 搜索会话则重开暂存的文件夹并恢复现场（openFolder 的 stash）。暂存的文件夹打不开了就回到启动页。
 * 正在进入会话时先等进入结束（后端已取消原目录会话，不能只是不 begin）：进成了就恢复。
 * then：会话中把范围换回当前文件夹：查询与筛选条不动，恢复之后用它原地过滤；恢复失败时查询仍在。
 * keepBar：筛选条不收起（会话中删光查询时，用户还在搜索框里）。
 */
export async function clearSearch(opts: { then?: SearchQuery; keepBar?: boolean } = {}): Promise<void> {
  cancelDupRun();
  const reset = { keepQuery: !!opts.then, keepBar: !!opts.then || !!opts.keepBar };
  resetSearch(reset);
  while (entering) {
    await entering.catch(() => {});
    // 进入在这期间 begin 了：模式与排序又被设成会话的，再复位一次
    resetSearch(reset);
  }
  await restoreStash(opts);
}

/** 当前根是搜索根时重开暂存的文件夹；then 见 clearSearch。 */
async function restoreStash(opts: { then?: SearchQuery }): Promise<void> {
  const stash = useSearch.getState().stash;
  if (!isSearchRoot(useCatalog.getState().root)) {
    useSearch.getState().setStash(null);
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
  const root: RootInfo | null = useCatalog.getState().root;
  const s = useSearch.getState();
  if (opts.then && root && !isSearchRoot(root) && s.mode === "idle" && sameQuery(s.query, opts.then)) {
    runSearch(opts.then);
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

/**
 * 在当前查询上加“查找相似”条件并改范围（Mod+Shift+F、右键菜单、拖图到搜索框、剪贴板）。
 * 只改查询：查询订阅会立即查询或进入搜索会话，这里不再自己调 runSearch / enterSession（免得重复请求）。
 */
export function applySimilar(similar: SimilarCond, scope: SearchScope): void {
  const s = useSearch.getState();
  s.setQuery(setCond({ ...s.query, scope }, { similar }));
  s.openBar();
}

/**
 * 详情面板点主色色块：以该色（适中、至少占 10%）加一个颜色条件，范围按默认。
 * 颜色已满 3 个时换掉最后一个。只改查询，查询订阅负责搜索。
 */
export function applyColorHex(hex: string, scope: SearchScope): void {
  const s = useSearch.getState();
  const cur = s.query.colors ?? [];
  const next: ColorCond = { target: { hex }, closeness: DEFAULT_CLOSENESS, minShare: DEFAULT_MIN_SHARE };
  const colors = cur.length < MAX_COLORS ? [...cur, next] : [...cur.slice(0, MAX_COLORS - 1), next];
  // 范围与颜色一次写进查询：分两次写会让查询订阅多开一次会话或多发一次查询
  s.setQuery(setCond({ ...s.query, scope }, { colors }));
  s.openBar();
}

const PROBE_ERRORS: ProbeError[] = ["notImage", "unreadable", "empty"];

/** 拖入文件或剪贴板取参照图：成功后加相似条件、范围改为全部素材库；失败用提示条说明，不改查询。 */
export async function similarFromProbe(probe: () => Promise<ProbeOk>): Promise<void> {
  try {
    const r = await probe();
    // 剪贴板图的显示名为空串：胶囊按界面语言显示“与剪贴板图片相似”
    // 有素材库才查全部素材库；没有素材库时范围按默认，免得下拉里没有的“全部”悄悄生效、结果全空
    const scope: SearchScope = useLibrary.getState().libraries.length > 0
      ? { kind: "all" }
      : defaultScope(useCatalog.getState().root, useLibrary.getState().rootLibs);
    applySimilar({ probe: r.probe, label: r.kind === "clipboard" ? "" : r.label }, scope);
  } catch (err) {
    const code = PROBE_ERRORS.find((c) => c === err) ?? "unreadable";
    showToast({ text: t(`search.probe.${code}`) });
  }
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
    if (s.query === prev.query || resetting) return;
    if (isEmpty(s.query)) {
      if (isEmpty(prev.query)) return;
      // 用户删光了文字与条件：同样回到没有过滤的状态；搜索会话（或正在进入）则回到暂存的文件夹（筛选条留着）
      cancelPending();
      if (entering || inSession()) void clearSearch({ keepBar: true });
      else if (s.mode === "inPlace") {
        s.setInPlace(null);
        s.setMode("idle");
      }
      return;
    }
    if (!sameQuery(prev.query, s.query)) {
      // 用户改查询：立即整份重算（搜索框自己已防抖 150 ms）
      cancelPending();
      if (s.mode === "inPlace" || s.active) runSearch(s.query, { keep: false });
    }
  });
  const offCatalog = useCatalog.subscribe((s, prev) => {
    if (s.root?.generation !== prev.root?.generation) {
      if (useSearch.getState().mode !== "inPlace") return;
      seq++;
      resultGen = null;
      // 换根：旧结果立即作废（不留在新条目上闪现），整份重查。
      // 同一路径重开（Mod+R 刷新、切换包含子目录、进入失败后保留视图重开）：同路径的 FileId 不变，
      // 旧结果留着继续过滤，等整份重查的结果到达再替换，网格不闪空、滚动位置不被夹回顶部
      if (!s.root || !prev.root || s.root.path !== prev.root.path) {
        useSearch.getState().setInPlace({ ids: new Set(), score: new Map(), pending: 0, offline: 0 });
      }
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
