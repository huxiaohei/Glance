// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { RootInfo, SearchQuery, SearchQueryResult } from "../ipc/types";
import { emptyQuery } from "../lib/searchQuery";
import { toImageEntry } from "../lib/deriveList";

const searchQuery = vi.fn();
const searchOpen = vi.fn();
const searchUpdate = vi.fn();
const openPath = vi.fn();
vi.mock("../ipc/api", () => ({
  searchQuery: (...a: unknown[]) => searchQuery(...a),
  searchOpen: (...a: unknown[]) => searchOpen(...a),
  searchUpdate: (...a: unknown[]) => searchUpdate(...a),
  openPath: (...a: unknown[]) => openPath(...a),
  recentsList: () => Promise.resolve([]),
  recentsNote: () => Promise.resolve(),
  thumbsSubscribe: () => Promise.resolve(),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn() }));
vi.mock("./recentsSync", () => ({ flushRecents: () => Promise.resolve() }));

const actions = await import("./searchActions");
const { useSearch } = await import("../stores/search");
const { useCatalog } = await import("../stores/catalog");
const { useListView } = await import("../stores/listView");
const { useSelection } = await import("../stores/selection");
const { useNav } = await import("../stores/nav");
const { useGridCtx, takePendingScroll } = await import("../stores/gridCtx");
const { openFolder, refreshFolder } = await import("./openFolder");
const { t } = await import("../i18n");
const { useToast } = await import("../stores/toast");

const root = (generation: number): RootInfo =>
  ({ generation, kind: "folder", path: "/r", name: "r", recursive: false, focus: null }) as RootInfo;

function result(ids: number[]): SearchQueryResult {
  return { items: ids.map((id) => ({ id, score: id / 10 })), pending: 0, offline: 0 };
}
const q = (text: string): SearchQuery => ({ text, scope: { kind: "folder" } });
const setEntries = (ids: number[]) => {
  const entries = new Map(ids.map((id) => [id, toImageEntry({
    id, relPath: `${id}.png`, name: `${id}.png`, size: 1, mtimeMs: 1, ext: "png",
  } as never)]));
  useCatalog.setState((s) => ({ entries, listVersion: s.listVersion + 1 }));
};
const flush = async () => { await vi.advanceTimersByTimeAsync(0); };

let stop: () => void;
beforeEach(() => {
  vi.useFakeTimers();
  searchQuery.mockReset();
  searchOpen.mockReset();
  searchUpdate.mockReset();
  openPath.mockReset();
  useSearch.getState().reset();
  useCatalog.getState().reset();
  useCatalog.getState().begin(root(1));
  setEntries([1, 2, 3, 4]);
  useListView.setState({ sort: "name", sortBeforeSearch: null });
  actions.resetSearchActions();
  stop = actions.startInPlaceSync();
});
afterEach(() => { stop(); vi.useRealTimers(); });

describe("runSearch", () => {
  it("写入结果并进入原地模式、排序改相关度", async () => {
    searchQuery.mockResolvedValue(result([2, 3]));
    useSearch.getState().setQuery(q("a"));
    await flush();
    const s = useSearch.getState();
    expect(s.mode).toBe("inPlace");
    expect([...s.inPlace!.ids]).toEqual([2, 3]);
    expect(s.inPlace!.score.get(3)).toBeCloseTo(0.3);
    expect(searchQuery.mock.calls[0][2]).toBe(1);
    expect(useListView.getState().sort).toBe("relevance");
  });

  it("没有文字只有条件时不切相关度", async () => {
    searchQuery.mockResolvedValue(result([2]));
    const query: SearchQuery = { ...emptyQuery({ kind: "folder" }), formats: ["png"] };
    actions.runSearch(query);
    await flush();
    expect(useListView.getState().sort).toBe("name");
  });

  it("非文件夹范围不走原地，改走搜索会话", async () => {
    searchOpen.mockReturnValue(new Promise(() => {}));
    actions.runSearch({ text: "a", scope: { kind: "all" } });
    await flush();
    expect(searchQuery).not.toHaveBeenCalled();
    expect(searchOpen).toHaveBeenCalledTimes(1);
  });

  it("过期 generation 的返回被丢弃", async () => {
    let resolve!: (r: SearchQueryResult) => void;
    searchQuery.mockReturnValue(new Promise((r) => { resolve = r; }));
    actions.runSearch(q("a"));
    useCatalog.getState().begin(root(2));
    resolve(result([1]));
    await flush();
    expect(useSearch.getState().inPlace?.ids.size ?? 0).toBe(0);
  });

  it("较新的请求先返回、较旧的后到时不覆盖", async () => {
    const resolvers: ((r: SearchQueryResult) => void)[] = [];
    searchQuery.mockImplementation(() => new Promise((r) => resolvers.push(r)));
    actions.runSearch(q("a"));
    actions.runSearch(q("ab"));
    resolvers[1](result([2]));
    await flush();
    resolvers[0](result([1, 3]));
    await flush();
    expect([...useSearch.getState().inPlace!.ids]).toEqual([2]);
  });
});

describe("粘住", () => {
  async function first() {
    searchQuery.mockResolvedValue(result([1, 2]));
    useSearch.getState().setQuery(q("a"));
    await flush();
  }

  it("changed 触发的同查询重查保留仍在条目里的旧结果，防抖 300 ms", async () => {
    await first();
    searchQuery.mockResolvedValue(result([3]));
    actions.onSearchChanged();
    await vi.advanceTimersByTimeAsync(299);
    expect(searchQuery).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(searchQuery).toHaveBeenCalledTimes(2);
    expect([...useSearch.getState().inPlace!.ids].sort()).toEqual([1, 2, 3]);
  });

  it("旧结果里已不在条目中的 id 被移出", async () => {
    await first();
    searchQuery.mockResolvedValue(result([3]));
    setEntries([2, 3, 4]); // listVersion 变化也触发重查
    await vi.advanceTimersByTimeAsync(300);
    expect([...useSearch.getState().inPlace!.ids].sort()).toEqual([2, 3]);
  });

  it("改查询整份重算，且不叠加 300 ms 防抖", async () => {
    await first();
    searchQuery.mockResolvedValue(result([3]));
    useSearch.getState().setQuery(q("ab"));
    await vi.advanceTimersByTimeAsync(0);
    expect(searchQuery).toHaveBeenCalledTimes(2);
    expect([...useSearch.getState().inPlace!.ids]).toEqual([3]);
  });

  it("refreshSearch 整份重算", async () => {
    await first();
    searchQuery.mockResolvedValue(result([3]));
    actions.refreshSearch();
    await flush();
    expect([...useSearch.getState().inPlace!.ids]).toEqual([3]);
  });

  it("每次都换新的 Set 与 Map 对象", async () => {
    await first();
    const before = useSearch.getState().inPlace!;
    actions.onSearchChanged();
    await vi.advanceTimersByTimeAsync(300);
    const after = useSearch.getState().inPlace!;
    expect(after.ids).not.toBe(before.ids);
    expect(after.score).not.toBe(before.score);
  });
});

describe("清空", () => {
  it("clear 后排序复原，在途与待发的重查作废", async () => {
    searchQuery.mockResolvedValue(result([1]));
    useSearch.getState().setQuery(q("a"));
    await flush();
    expect(useListView.getState().sort).toBe("relevance");
    actions.onSearchChanged();
    useSearch.getState().clear();
    await vi.advanceTimersByTimeAsync(500);
    expect(useListView.getState().sort).toBe("name");
    expect(searchQuery).toHaveBeenCalledTimes(1);
    expect(useSearch.getState().inPlace).toBeNull();
  });

  it("changed 在没有搜索时不查询", async () => {
    actions.onSearchChanged();
    await vi.advanceTimersByTimeAsync(500);
    expect(searchQuery).not.toHaveBeenCalled();
  });
});

describe("换根", () => {
  it("换根后立即作废旧结果，重查不并入旧根的 id", async () => {
    searchQuery.mockResolvedValue(result([1, 2]));
    useSearch.getState().setQuery(q("a"));
    await flush();
    useCatalog.getState().begin({ ...root(2), path: "/q", name: "q" });
    setEntries([1, 2, 3]);
    expect(useSearch.getState().inPlace!.ids.size).toBe(0);
    searchQuery.mockResolvedValue(result([3]));
    await vi.advanceTimersByTimeAsync(300);
    expect([...useSearch.getState().inPlace!.ids]).toEqual([3]);
    expect(searchQuery.mock.calls[searchQuery.mock.calls.length - 1][2]).toBe(2);
  });
});

describe("原地过滤中刷新（同一路径换会话代号）", () => {
  it("旧结果留着直到新结果到达再换，不先清空；过期的返回照样丢弃", async () => {
    searchQuery.mockResolvedValue(result([1, 2]));
    useSearch.getState().setQuery(q("a"));
    await flush();
    let resolve!: (r: SearchQueryResult) => void;
    searchQuery.mockReturnValue(new Promise<SearchQueryResult>((r) => { resolve = r; }));
    openPath.mockImplementationOnce(async (path: string, recursive: boolean, _seq, _restore, onEvent: (e: unknown) => void) => {
      onEvent({ type: "batch", generation: 2, entries: [1, 2, 3, 4].map((id) => ({ id, relPath: `${id}.png`, size: 1, mtimeMs: 1 })) });
      onEvent({ type: "done", generation: 2, total: 4 });
      return { generation: 2, kind: "folder", path, name: "r", recursive, focus: null };
    });
    await refreshFolder();
    expect(useCatalog.getState().root?.generation).toBe(2);
    // 网格不闪空：上一份结果（同路径的 FileId 不变）在新结果到达前照常过滤
    expect(useSearch.getState().mode).toBe("inPlace");
    expect([...useSearch.getState().inPlace!.ids]).toEqual([1, 2]);
    await vi.advanceTimersByTimeAsync(300);
    expect(searchQuery.mock.calls[searchQuery.mock.calls.length - 1][2]).toBe(2);
    expect([...useSearch.getState().inPlace!.ids]).toEqual([1, 2]);
    // 新结果整份替换，不并入旧结果（刷新是整份重算）
    resolve(result([2]));
    await flush();
    expect([...useSearch.getState().inPlace!.ids]).toEqual([2]);
  });
});

describe("applyColorHex", () => {
  it("范围与颜色一次写进查询（只触发一次查询变化）；满 3 个时换掉最后一个", () => {
    searchQuery.mockReturnValue(new Promise(() => {}));
    useSearch.getState().setQuery({ ...q("a"), colors: [] });
    const seen: SearchQuery[] = [];
    const off = useSearch.subscribe((st, prev) => { if (st.query !== prev.query) seen.push(st.query); });
    actions.applyColorHex("#112233", { kind: "folder" });
    expect(seen).toHaveLength(1);
    expect(seen[0].colors?.map((c) => c.target)).toEqual([{ hex: "#112233" }]);
    actions.applyColorHex("#445566", { kind: "folder" });
    actions.applyColorHex("#778899", { kind: "folder" });
    seen.length = 0;
    actions.applyColorHex("#aabbcc", { kind: "folder" });
    off();
    expect(seen).toHaveLength(1);
    expect(seen[0].colors?.map((c) => c.target)).toEqual([{ hex: "#112233" }, { hex: "#445566" }, { hex: "#aabbcc" }]);
  });
});

describe("查询失败", () => {
  it("有上次结果时保留它", async () => {
    searchQuery.mockResolvedValue(result([1, 2]));
    useSearch.getState().setQuery(q("a"));
    await flush();
    searchQuery.mockRejectedValue("boom");
    actions.refreshSearch();
    await flush();
    expect([...useSearch.getState().inPlace!.ids]).toEqual([1, 2]);
  });

  it("没有结果时落成明确的空结果，不留 null", async () => {
    searchQuery.mockRejectedValue("boom");
    useSearch.getState().setQuery(q("a"));
    await flush();
    const s = useSearch.getState();
    expect(s.mode).toBe("inPlace");
    expect(s.inPlace).not.toBeNull();
    expect(s.inPlace!.ids.size).toBe(0);
  });
});

describe("查询删空", () => {
  it("setQuery 空查询：回到 idle、结果清掉、排序复原", async () => {
    searchQuery.mockResolvedValue(result([1]));
    useSearch.getState().setQuery(q("a"));
    await flush();
    useSearch.getState().setQuery(q(""));
    const s = useSearch.getState();
    expect(s.mode).toBe("idle");
    expect(s.inPlace).toBeNull();
    expect(useListView.getState().sort).toBe("name");
    await vi.advanceTimersByTimeAsync(500);
    expect(searchQuery).toHaveBeenCalledTimes(1);
  });
});

describe("搜索会话：进入与恢复", () => {
  type Ev = (e: unknown) => void;

  const FOLDER: RootInfo = { generation: 1, kind: "folder", path: "/r", name: "r", recursive: false, focus: null };
  const wire = (id: number, relPath: string) => ({ id, relPath, size: id, mtimeMs: id });
  const FILES = [wire(1, "a/1.png"), wire(2, "a/2.png"), wire(3, "b/3.png"), wire(4, "4.png")];
  const sq = (text: string): SearchQuery => ({ text, scope: { kind: "all" } });
  const searchRoot = (generation: number, name = "搜索结果"): RootInfo =>
    ({ generation, kind: "search", path: "", name, recursive: true, focus: null });

  /** searchOpen：返回搜索根，并经 Channel 灌入结果；搜索会话里 metaProgress 先于 done。 */
  function openWith(generation: number, ids: number[]) {
    searchOpen.mockImplementationOnce(async (_q, _c, name: string, _seq, onEvent: Ev) => {
      onEvent({ type: "batch", generation, entries: ids.map((id) => wire(id, `库/${id}.png`)) });
      onEvent({ type: "metaProgress", generation, done: ids.length, total: ids.length, finished: true });
      onEvent({ type: "done", generation, total: ids.length });
      return { root: searchRoot(generation, name), pending: 2, offline: 1 };
    });
  }
  /** openPath：重新打开暂存的文件夹，扫描照常送来全部文件。focus 模拟后端带回的焦点。 */
  function reopenWith(generation: number, focus: number | null = null) {
    openPath.mockImplementationOnce(async (path: string, recursive: boolean, _seq, _restore, onEvent: Ev) => {
      onEvent({ type: "batch", generation, entries: FILES });
      onEvent({ type: "done", generation, total: FILES.length });
      return { generation, kind: "folder", path, name: "r", recursive, focus };
    });
  }

  beforeEach(() => {
    useNav.getState().reset();
    const c = useCatalog.getState();
    c.reset();
    c.begin(FOLDER);
    c.apply({ type: "batch", generation: 1, entries: FILES });
    c.apply({ type: "done", generation: 1, total: 4 });
    useListView.setState({
      sort: "size", groupBy: "day", fallbackSort: "size", sortBeforeSearch: null, dirFilter: "a",
      collapsed: new Set(["2026-01-01"]), collapsedFor: "day", includeSubdirs: false, treeVisible: false,
    });
    useSelection.getState().set({ ids: new Set([2, 3]), focus: 3, anchor: 2 });
    useGridCtx.setState({ scrollTop: () => 420 });
  });

  const listSnapshot = () => {
    const l = useListView.getState();
    return {
      sort: l.sort, groupBy: l.groupBy, fallbackSort: l.fallbackSort, dirFilter: l.dirFilter,
      collapsed: [...l.collapsed], collapsedFor: l.collapsedFor, includeSubdirs: l.includeSubdirs, treeVisible: l.treeVisible,
    };
  };

  it("打开智能文件夹：以它的名字进入会话，查询进仓库、记为正在编辑，不重复发请求", async () => {
    openWith(5, [10]);
    await actions.openSmartFolder({ id: 4, name: "封面候选", query: sq("cat") });
    expect(searchOpen).toHaveBeenCalledTimes(1);
    expect(searchOpen.mock.calls[0][2]).toBe("封面候选");
    const s = useSearch.getState();
    expect(s.query.text).toBe("cat");
    expect(s.editingSmart).toBe(4);
    expect(s.barOpen).toBe(true);
    expect(useCatalog.getState().root?.name).toBe("封面候选");
  });

  it("已在会话里点另一个智能文件夹：重新以新名字打开，暂存沿用，editingSmart 换成新的", async () => {
    openWith(5, [10]);
    await actions.openSmartFolder({ id: 4, name: "甲", query: sq("cat") });
    openWith(6, [11]);
    await actions.openSmartFolder({ id: 5, name: "乙", query: sq("dog") });
    expect(searchOpen).toHaveBeenCalledTimes(2);
    expect(useCatalog.getState().root?.name).toBe("乙");
    expect(useSearch.getState().editingSmart).toBe(5);
    expect(useSearch.getState().stash?.root.path).toBe("/r");
    expect(searchUpdate).not.toHaveBeenCalled();
  });

  it("智能文件夹还没进完就打开别的文件夹：editingSmart 清掉", async () => {
    useSearch.getState().setEditingSmart(4);
    openPath.mockImplementationOnce(async (path: string, recursive: boolean) => ({
      generation: 9, kind: "folder", path, name: "z", recursive, focus: null,
    }));
    await openFolder("/z");
    expect(useSearch.getState().editingSmart).toBeNull();
  });

  it("进入：根换成搜索根、条目是结果，暂存记下原文件夹，计数按代号记下", async () => {
    openWith(5, [10, 11]);
    const before = listSnapshot();
    await actions.enterSession(sq("cat"), "搜索结果");
    const c = useCatalog.getState();
    expect(c.root?.kind).toBe("search");
    expect([...c.entries.keys()].sort()).toEqual([10, 11]);
    // metaProgress 先于 done 也照收
    expect(c.metaReady).toBe(true);
    expect(c.scanning).toBe(false);
    const s = useSearch.getState();
    expect(s.mode).toBe("session");
    expect(s.session).toEqual({ pending: 2, offline: 1 });
    expect(s.sessionGen).toBe(5);
    expect(s.stash?.root.path).toBe("/r");
    expect(s.stash?.entries.size).toBe(4);
    expect(s.stash?.scrollTop).toBe(420);
    expect(s.stash?.selection).toEqual({ ids: [2, 3], focus: 3, anchor: 2 });
    expect(s.stash?.list).toMatchObject({ sort: before.sort, groupBy: before.groupBy, dirFilter: "a", includeSubdirs: false });
    expect(useListView.getState().sort).toBe("relevance");
    expect(useListView.getState().dirFilter).toBeNull();
    expect(useListView.getState().groupBy).toBe("dir");
    expect(useSelection.getState().ids.size).toBe(0);
    expect(useNav.getState().stack).toEqual([{ kind: "grid" }]);
    const [, , name, seq] = searchOpen.mock.calls[0];
    expect(name).toBe("搜索结果");
    expect(typeof seq).toBe("number");
  });

  it("clearSearch：一切回到进入前（根、条目、列表选项、选中与焦点、滚动位置），不进入单张视图", async () => {
    openWith(5, [10]);
    const before = listSnapshot();
    useSearch.getState().setQuery(sq("cat"));
    await vi.advanceTimersByTimeAsync(50);
    reopenWith(6, 3);
    await actions.clearSearch();
    const c = useCatalog.getState();
    expect(c.root).toMatchObject({ kind: "folder", path: "/r", recursive: false, generation: 6 });
    expect(c.entries.size).toBe(4);
    expect(c.scanning).toBe(false);
    expect(listSnapshot()).toEqual(before);
    const sel = useSelection.getState();
    expect([...sel.ids].sort()).toEqual([2, 3]);
    expect(sel.focus).toBe(3);
    expect(sel.anchor).toBe(2);
    expect(takePendingScroll(6)).toBe(420);
    expect(useNav.getState().stack).toEqual([{ kind: "grid" }]);
    const s = useSearch.getState();
    expect(s.stash).toBeNull();
    expect(s.mode).toBe("idle");
    expect(s.session).toBeNull();
    expect(s.barOpen).toBe(false);
    expect(s.query.text).toBe("");
    // 重开暂存的文件夹不按最近目录恢复
    expect(openPath.mock.calls[0].slice(0, 2)).toEqual(["/r", false]);
    expect(openPath.mock.calls[0][3]).toBe(false);
  });

  it("恢复时条目先放回：begin 那一刻网格就有原来的条目，扫描少了的文件在 done 时移除", async () => {
    openWith(5, [10]);
    await actions.enterSession(sq("cat"), "搜索结果");
    const sizes: number[] = [];
    const off = useCatalog.subscribe((s, p) => { if (s.root !== p.root && s.root?.kind === "folder") sizes.push(s.entries.size); });
    openPath.mockImplementationOnce(async (path: string, recursive: boolean, _seq, _restore, onEvent: Ev) => {
      onEvent({ type: "batch", generation: 6, entries: FILES.slice(0, 3) });
      onEvent({ type: "done", generation: 6, total: 3 });
      return { generation: 6, kind: "folder", path, name: "r", recursive, focus: null };
    });
    await actions.clearSearch();
    off();
    expect(sizes).toEqual([4]);
    expect([...useCatalog.getState().entries.keys()].sort()).toEqual([1, 2, 3]);
  });

  it("会话中再搜：走 searchUpdate，不重开会话，计数更新", async () => {
    openWith(5, [10]);
    await actions.enterSession(sq("cat"), "搜索结果");
    searchUpdate.mockResolvedValue({ pending: 0, offline: 0 });
    await actions.enterSession(sq("dog"), "搜索结果");
    expect(searchOpen).toHaveBeenCalledTimes(1);
    expect(searchUpdate).toHaveBeenCalledWith(5, sq("dog"), expect.anything(), false);
    expect(useSearch.getState().session).toEqual({ pending: 0, offline: 0 });
    expect(useSearch.getState().stash?.root.path).toBe("/r");
  });

  it("会话中 searchUpdate 失败：保留上次的计数与结果", async () => {
    openWith(5, [10]);
    await actions.enterSession(sq("cat"), "搜索结果");
    searchUpdate.mockRejectedValue({ code: "superseded" });
    await actions.enterSession(sq("dog"), "搜索结果");
    expect(useSearch.getState().session).toEqual({ pending: 2, offline: 1 });
    expect(useCatalog.getState().entries.has(10)).toBe(true);
  });

  it("查询改成素材库范围：不再叠加防抖，经同一条订阅立即进入会话", async () => {
    openWith(5, [10]);
    useSearch.getState().setQuery(sq("cat"));
    await vi.advanceTimersByTimeAsync(0);
    expect(searchOpen).toHaveBeenCalledTimes(1);
    expect(searchOpen.mock.calls[0][2]).toBe(t("search.sessionName"));
    expect(useSearch.getState().mode).toBe("session");
  });

  it("会话中删光查询：回到原文件夹", async () => {
    openWith(5, [10]);
    useSearch.getState().setQuery(sq("cat"));
    await vi.advanceTimersByTimeAsync(50);
    reopenWith(6);
    useSearch.getState().setQuery(sq(""));
    await vi.advanceTimersByTimeAsync(0);
    expect(useCatalog.getState().root?.path).toBe("/r");
    expect(useSearch.getState().stash).toBeNull();
  });

  it("refreshFolder 在会话中重算当前查询：searchUpdate(refresh = true)，不打开路径", async () => {
    openWith(5, [10]);
    useSearch.getState().setQuery(sq("cat"));
    await vi.advanceTimersByTimeAsync(50);
    searchUpdate.mockResolvedValue({ pending: 1, offline: 0 });
    await refreshFolder();
    expect(searchUpdate).toHaveBeenCalledWith(5, sq("cat"), expect.anything(), true);
    expect(openPath).not.toHaveBeenCalled();
    expect(useSearch.getState().session).toEqual({ pending: 1, offline: 0 });
  });

  it("会话中打开别的文件夹：丢弃暂存与搜索，照常打开", async () => {
    openWith(5, [10]);
    useSearch.getState().setQuery(sq("cat"));
    await vi.advanceTimersByTimeAsync(50);
    openPath.mockImplementationOnce(async (path: string, recursive: boolean, _seq, _restore, onEvent: Ev) => {
      onEvent({ type: "done", generation: 6, total: 0 });
      return { generation: 6, kind: "folder", path, name: "q", recursive, focus: null };
    });
    await openFolder("/q", true);
    const s = useSearch.getState();
    expect(s.stash).toBeNull();
    expect(s.mode).toBe("idle");
    expect(s.query.text).toBe("");
    expect(useCatalog.getState().root?.path).toBe("/q");
    // 换目录照常复位列表选项，不是暂存里的
    expect(useListView.getState().dirFilter).toBeNull();
    expect(useListView.getState().sort).toBe("size");
  });

  it("恢复被更新的打开取代：不写回暂存，也不留在一半", async () => {
    openWith(5, [10]);
    await actions.enterSession(sq("cat"), "搜索结果");
    let release!: () => void;
    openPath.mockImplementationOnce(() => new Promise((_r, rej) => { release = () => rej({ code: "superseded" }); }));
    const clearing = actions.clearSearch();
    await flush();
    openPath.mockImplementationOnce(async (path: string, recursive: boolean, _seq, _restore, onEvent: Ev) => {
      onEvent({ type: "done", generation: 7, total: 0 });
      return { generation: 7, kind: "folder", path, name: "q", recursive, focus: null };
    });
    await openFolder("/q", true);
    release();
    await clearing;
    expect(useCatalog.getState().root?.path).toBe("/q");
    expect(useSearch.getState().stash).toBeNull();
    expect(useSelection.getState().ids.size).toBe(0);
  });

  it("从原地过滤进入会话：暂存的是原排序，不是相关度", async () => {
    searchQuery.mockResolvedValue(result([1]));
    useSearch.getState().setQuery(q("a"));
    await flush();
    expect(useListView.getState().sort).toBe("relevance");
    openWith(5, [10]);
    await actions.enterSession(sq("a"), "搜索结果");
    expect(useSearch.getState().stash?.list.sort).toBe("size");
    expect(useSearch.getState().inPlace).toBeNull();
  });

  it("暂存的文件夹打不开了：回到启动页，不停在没有搜索的搜索根上", async () => {
    openWith(5, [10]);
    await actions.enterSession(sq("cat"), "搜索结果");
    openPath.mockRejectedValueOnce({ code: "notFound" });
    await actions.clearSearch();
    expect(useCatalog.getState().root).toBeNull();
    expect(useSearch.getState().stash).toBeNull();
  });
});

describe("搜索会话：进入途中的竞态与进入失败", () => {
  type Ev = (e: unknown) => void;
  const FOLDER: RootInfo = { generation: 1, kind: "folder", path: "/r", name: "r", recursive: false, focus: null };
  const wire = (id: number, relPath: string) => ({ id, relPath, size: id, mtimeMs: id });
  const FILES = [wire(1, "a/1.png"), wire(2, "a/2.png"), wire(3, "b/3.png"), wire(4, "4.png")];
  const sq = (text: string): SearchQuery => ({ text, scope: { kind: "all" } });

  /** searchOpen 挂起，返回放行函数：放行时灌入结果并返回搜索根。 */
  function pendingOpen() {
    let release!: (generation: number, ids: number[]) => void;
    searchOpen.mockImplementationOnce((_q, _c, name: string, _seq, onEvent: Ev) => new Promise((resolve) => {
      release = (generation, ids) => {
        onEvent({ type: "batch", generation, entries: ids.map((id) => wire(id, `库/${id}.png`)) });
        onEvent({ type: "done", generation, total: ids.length });
        resolve({ root: { generation, kind: "search", path: "", name, recursive: true, focus: null }, pending: 0, offline: 0 });
      };
    }));
    return (generation: number, ids: number[]) => release(generation, ids);
  }
  function reopenWith(generation: number, files = FILES) {
    openPath.mockImplementationOnce(async (path: string, recursive: boolean, _seq, _restore, onEvent: Ev) => {
      onEvent({ type: "batch", generation, entries: files });
      onEvent({ type: "done", generation, total: files.length });
      return { generation, kind: "folder", path, name: "r", recursive, focus: null };
    });
  }

  beforeEach(() => {
    useNav.getState().reset();
    useToast.setState({ current: null });
    const c = useCatalog.getState();
    c.reset();
    c.begin(FOLDER);
    c.apply({ type: "batch", generation: 1, entries: FILES });
    c.apply({ type: "done", generation: 1, total: 4 });
    useListView.setState({ sort: "size", groupBy: "dir", fallbackSort: "size", sortBeforeSearch: null, dirFilter: null, includeSubdirs: false });
    useSelection.getState().set({ ids: new Set([2]), focus: 2, anchor: 2 });
  });

  it("searchOpen 在途时删光查询：放行后回到原文件夹，暂存为 null", async () => {
    const release = pendingOpen();
    useSearch.getState().setQuery(sq("cat"));
    await vi.advanceTimersByTimeAsync(300);
    expect(searchOpen).toHaveBeenCalledTimes(1);
    useSearch.getState().setQuery(sq(""));
    reopenWith(6);
    release(5, [10]);
    await vi.advanceTimersByTimeAsync(0);
    const c = useCatalog.getState();
    expect(c.root).toMatchObject({ kind: "folder", path: "/r", generation: 6 });
    expect(c.entries.size).toBe(4);
    expect(useSearch.getState().stash).toBeNull();
    expect(useSearch.getState().mode).toBe("idle");
    expect([...useSelection.getState().ids]).toEqual([2]);
  });

  it("searchOpen 在途时 clearSearch：等进入结束再恢复", async () => {
    const release = pendingOpen();
    const entering = actions.enterSession(sq("cat"), "搜索结果");
    await flush();
    const clearing = actions.clearSearch();
    reopenWith(6);
    release(5, [10]);
    await entering;
    await clearing;
    expect(useCatalog.getState().root).toMatchObject({ kind: "folder", path: "/r" });
    expect(useSearch.getState().stash).toBeNull();
    expect(useSearch.getState().mode).toBe("idle");
  });

  it("从原地过滤进入、在途时删光查询：同样回到原文件夹，排序复原", async () => {
    searchQuery.mockResolvedValue(result([1]));
    useSearch.getState().setQuery(q("a"));
    await flush();
    const release = pendingOpen();
    useSearch.getState().setQuery(sq("a"));
    await vi.advanceTimersByTimeAsync(300);
    expect(searchOpen).toHaveBeenCalledTimes(1);
    useSearch.getState().setQuery(sq(""));
    reopenWith(6);
    release(5, [10]);
    await vi.advanceTimersByTimeAsync(0);
    expect(useCatalog.getState().root).toMatchObject({ kind: "folder", path: "/r" });
    expect(useSearch.getState().mode).toBe("idle");
    expect(useSearch.getState().inPlace).toBeNull();
    expect(useListView.getState().sort).toBe("size");
  });

  it("两次 enterSession 都在第一次返回前发出：暂存只从原文件夹记一次，最后是第二个查询的会话", async () => {
    const releaseA = pendingOpen();
    const releaseB = pendingOpen();
    const a = actions.enterSession(sq("cat"), "搜索结果");
    const b = actions.enterSession(sq("dog"), "搜索结果");
    await flush();
    expect(searchOpen).toHaveBeenCalledTimes(2);
    releaseB(6, [20]);
    releaseA(5, [10]);
    await a;
    await b;
    const c = useCatalog.getState();
    expect(c.root).toMatchObject({ kind: "search", generation: 6 });
    expect([...c.entries.keys()]).toEqual([20]);
    const s = useSearch.getState();
    expect(s.mode).toBe("session");
    expect(s.sessionGen).toBe(6);
    expect(s.stash?.root.path).toBe("/r");
    expect(s.stash?.entries.size).toBe(4);
    expect(s.stash?.selection.ids).toEqual([2]);
    expect(searchOpen.mock.calls[1][0]).toEqual(sq("dog"));
  });

  it("进入失败在 begin 之前（notFound）：原文件夹不动，搜索复位并提示", async () => {
    searchQuery.mockResolvedValue(result([1]));
    useSearch.getState().setQuery(q("a"));
    await flush();
    searchOpen.mockRejectedValueOnce({ code: "notFound" });
    useSearch.getState().setQuery(sq("a"));
    await vi.advanceTimersByTimeAsync(300);
    expect(openPath).not.toHaveBeenCalled();
    expect(useCatalog.getState().root?.generation).toBe(1);
    const s = useSearch.getState();
    expect(s.mode).toBe("idle");
    expect(s.inPlace).toBeNull();
    expect(s.stash).toBeNull();
    expect(useListView.getState().sort).toBe("size");
    expect(useToast.getState().current?.text).toBe(t("search.openFailed"));
  });

  it("进入失败在 begin 之后（后端已取消目录会话）：重开原文件夹并保留现场，提示", async () => {
    searchOpen.mockRejectedValueOnce({ code: "unreadable" });
    openPath.mockImplementationOnce(async (path: string, recursive: boolean, _seq, restore: boolean, onEvent: Ev) => {
      expect(restore).toBe(false);
      onEvent({ type: "batch", generation: 6, entries: FILES });
      onEvent({ type: "done", generation: 6, total: 4 });
      return { generation: 6, kind: "folder", path, name: "r", recursive, focus: null };
    });
    await actions.enterSession(sq("cat"), "搜索结果");
    await flush();
    expect(openPath.mock.calls[0].slice(0, 2)).toEqual(["/r", false]);
    const c = useCatalog.getState();
    expect(c.root).toMatchObject({ kind: "folder", path: "/r", generation: 6 });
    expect(c.entries.size).toBe(4);
    expect(useListView.getState().sort).toBe("size");
    expect([...useSelection.getState().ids]).toEqual([2]);
    expect(useSearch.getState().mode).toBe("idle");
    expect(useToast.getState().current?.text).toBe(t("search.openFailed"));
  });

  it("会话中把范围换回当前文件夹：查询与筛选条不清空，恢复后在原文件夹里原地过滤", async () => {
    const release = pendingOpen();
    const entering = actions.enterSession(sq("cat"), "搜索结果");
    await flush();
    release(5, [10]);
    await entering;
    useSearch.getState().setQuery(sq("cat"));
    useSearch.getState().openBar();
    reopenWith(6);
    searchQuery.mockResolvedValue(result([1]));
    const seen: string[] = [];
    const off = useSearch.subscribe((st) => { seen.push(`${st.query.text}|${st.barOpen}`); });
    useSearch.getState().setQuery(q("cat"));
    await vi.advanceTimersByTimeAsync(300);
    await vi.advanceTimersByTimeAsync(300);
    off();
    expect(seen.every((x) => x === "cat|true")).toBe(true);
    expect(useCatalog.getState().root).toMatchObject({ kind: "folder", path: "/r" });
    expect(searchQuery).toHaveBeenCalled();
    expect(searchQuery.mock.calls[searchQuery.mock.calls.length - 1][2]).toBe(6);
    expect(useSearch.getState().mode).toBe("inPlace");
  });

  it("会话中换回当前文件夹而恢复失败：查询保留", async () => {
    const release = pendingOpen();
    const entering = actions.enterSession(sq("cat"), "搜索结果");
    await flush();
    release(5, [10]);
    await entering;
    openPath.mockRejectedValueOnce({ code: "notFound" });
    useSearch.getState().setQuery(q("cat"));
    await vi.advanceTimersByTimeAsync(300);
    await flush();
    expect(useCatalog.getState().root).toBeNull();
    expect(useSearch.getState().query).toEqual(q("cat"));
  });
});
