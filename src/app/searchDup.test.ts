// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { CatalogEvent, RootInfo, WireEntry } from "../ipc/types";
import { toImageEntry } from "../lib/deriveList";

const searchDup = vi.fn();
const searchDupCancel = vi.fn();
const searchOpen = vi.fn();
const searchQuery = vi.fn();
const searchUpdate = vi.fn();
const openPath = vi.fn();
vi.mock("../ipc/api", () => ({
  searchDup: (...a: unknown[]) => searchDup(...a),
  searchDupCancel: (...a: unknown[]) => searchDupCancel(...a),
  searchOpen: (...a: unknown[]) => searchOpen(...a),
  searchQuery: (...a: unknown[]) => searchQuery(...a),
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
const { useToast } = await import("../stores/toast");
const { openFolder } = await import("./openFolder");
const { t } = await import("../i18n");

type Ev = (e: CatalogEvent) => void;
const folder = (generation: number): RootInfo =>
  ({ generation, kind: "folder", path: "/r", name: "r", recursive: false, focus: null }) as RootInfo;
const w = (id: number, dup?: number): WireEntry => ({ id, relPath: `${id}.png`, size: 1, mtimeMs: 1, ...(dup ? { dup } : {}) }) as WireEntry;

/** 两组：组 1 是 10、11（11 像素更大）、12，组 2 是 20、21。 */
const WIRE = [w(10, 1), w(11, 1), w(12, 1), w(20, 2), w(21, 2)];
const DIMS: CatalogEvent = {
  type: "dims", generation: 7,
  items: [
    { id: 10, w: 10, h: 10 }, { id: 11, w: 100, h: 100 }, { id: 12, w: 5, h: 5 },
    { id: 20, w: 8, h: 8 }, { id: 21, w: 9, h: 9 },
  ],
};

function dupRoot(onEvent: Ev, opts: { emit?: boolean } = {}): RootInfo {
  if (opts.emit !== false) {
    onEvent({ type: "batch", generation: 7, entries: WIRE });
    onEvent(DIMS);
    onEvent({ type: "done", generation: 7, total: WIRE.length });
    onEvent({ type: "metaProgress", generation: 7, done: 5, total: 5, finished: true });
  }
  return { generation: 7, kind: "search", path: "", name: "dup", recursive: true, focus: null } as RootInfo;
}

let stop: () => void;
beforeEach(() => {
  vi.useFakeTimers();
  for (const m of [searchDup, searchDupCancel, searchOpen, searchQuery, searchUpdate, openPath]) m.mockReset();
  searchDupCancel.mockResolvedValue(undefined);
  useSearch.getState().reset();
  useCatalog.getState().reset();
  useCatalog.getState().begin(folder(1));
  useCatalog.setState({
    entries: new Map([1, 2].map((id) => [id, toImageEntry({ id, relPath: `${id}.png`, name: `${id}.png`, size: 1, mtimeMs: 1, ext: "png" } as never)])),
  });
  useListView.setState({ sort: "name", groupBy: "day", collapsed: new Set(), collapsedFor: "dir", sortBeforeSearch: null });
  useSelection.getState().clear();
  useToast.setState({ current: null });
  actions.resetSearchActions();
  stop = actions.startInPlaceSync();
});
afterEach(() => { stop(); vi.useRealTimers(); });

describe("enterDupSession", () => {
  it("两种模式各调 searchDup 一次，名字带模式，进入搜索会话、分组固定按组、暂存原文件夹", async () => {
    searchDup.mockImplementation(async (_l, _m, _n, _s, onEvent: Ev) => dupRoot(onEvent));
    await actions.enterDupSession(3, "exact");
    expect(searchDup).toHaveBeenCalledTimes(1);
    expect(searchDup.mock.calls[0].slice(0, 3)).toEqual([3, "exact", t("dup.session.exact")]);
    expect(useCatalog.getState().root?.kind).toBe("search");
    expect(useListView.getState().groupBy).toBe("dup");
    const s = useSearch.getState();
    expect(s.mode).toBe("session");
    expect(s.dup).toBe(true);
    expect(s.stash?.root.path).toBe("/r");
    expect(s.stash?.list.groupBy).toBe("day");
    expect(searchOpen).not.toHaveBeenCalled();
    searchDup.mockImplementation(async (_l, _m, _n, _s, onEvent: Ev) => dupRoot(onEvent));
    await actions.enterDupSession(3, "near");
    expect(searchDup.mock.calls[1].slice(0, 3)).toEqual([3, "near", t("dup.session.near")]);
  });

  it("进入后默认选中每组除第一张（像素最多）外的全部", async () => {
    searchDup.mockImplementation(async (_l, _m, _n, _s, onEvent: Ev) => dupRoot(onEvent));
    await actions.enterDupSession(3, "exact");
    expect([...useSelection.getState().ids].sort((a, b) => a - b)).toEqual([10, 12, 20]);
  });

  it("查询订阅不会对查重会话发普通搜索", async () => {
    searchDup.mockImplementation(async (_l, _m, _n, _s, onEvent: Ev) => dupRoot(onEvent));
    await actions.enterDupSession(3, "exact");
    await vi.advanceTimersByTimeAsync(1000);
    expect(searchOpen).not.toHaveBeenCalled();
  });

  it("清除搜索：回到原文件夹，分组方式与暂存一致，查重标志清掉", async () => {
    searchDup.mockImplementation(async (_l, _m, _n, _s, onEvent: Ev) => dupRoot(onEvent));
    await actions.enterDupSession(3, "exact");
    openPath.mockImplementationOnce(async (path: string, recursive: boolean) => ({ generation: 8, kind: "folder", path, name: "r", recursive, focus: null }));
    await actions.clearSearch();
    expect(useCatalog.getState().root?.path).toBe("/r");
    expect(useListView.getState().groupBy).toBe("day");
    expect(useSearch.getState().dup).toBe(false);
  });

  it("进度只在本前端发起的查重期间采用，结束后清掉", async () => {
    useSearch.getState().apply({ type: "dupProgress", done: 1, total: 9 });
    expect(useSearch.getState().dupProgress).toBeNull();
    let release!: () => void;
    searchDup.mockImplementation((_l, _m, _n, _s, onEvent: Ev) => new Promise<RootInfo>((res) => {
      release = () => res(dupRoot(onEvent));
    }));
    const p = actions.enterDupSession(3, "exact");
    await vi.advanceTimersByTimeAsync(0);
    useSearch.getState().apply({ type: "dupProgress", done: 2, total: 9 });
    expect(useSearch.getState().dupProgress).toEqual({ done: 2, total: 9 });
    release();
    await p;
    expect(useSearch.getState().dupProgress).toBeNull();
    expect(useSearch.getState().dupRunning).toBe(false);
  });

  it("超过 500 ms 出现带取消的进度提示条，取消调 searchDupCancel；结束后提示条收起", async () => {
    let reject!: (e: unknown) => void;
    searchDup.mockImplementation(() => new Promise<RootInfo>((_r, rej) => { reject = rej; }));
    const p = actions.enterDupSession(3, "exact");
    await vi.advanceTimersByTimeAsync(600);
    useSearch.getState().apply({ type: "dupProgress", done: 3, total: 10 });
    const cur = useToast.getState().current!;
    expect(cur.busy).toBe(true);
    expect(cur.progress).toEqual({ done: 3, total: 10 });
    const cancel = cur.actions!.find((a) => a.label === t("dup.cancel"))!;
    cancel.run();
    expect(searchDupCancel).toHaveBeenCalledTimes(1);
    reject({ code: "superseded" });
    await p;
    expect(useToast.getState().current).toBeNull();
  });

  it("取消或被取代：不开会话、不报错、复位进度", async () => {
    searchDup.mockRejectedValue({ code: "superseded" });
    await actions.enterDupSession(3, "exact");
    expect(useCatalog.getState().root?.kind).toBe("folder");
    expect(useToast.getState().current).toBeNull();
    expect(useSearch.getState().dupRunning).toBe(false);
    expect(useSearch.getState().dupProgress).toBeNull();
    expect(useSearch.getState().dup).toBe(false);
  });

  it("失败（库不在等）：提示一次，网格保持原文件夹", async () => {
    searchDup.mockRejectedValue({ code: "notFound" });
    await actions.enterDupSession(3, "exact");
    expect(useToast.getState().current?.text).toBe(t("search.openFailed"));
    expect(useCatalog.getState().root?.kind).toBe("folder");
  });

  it("查重进行中打开别的文件夹：先取消后端的查重", async () => {
    searchDup.mockImplementation(() => new Promise<RootInfo>(() => {}));
    void actions.enterDupSession(3, "exact");
    await vi.advanceTimersByTimeAsync(0);
    openPath.mockImplementationOnce(async (path: string, recursive: boolean) => ({ generation: 9, kind: "folder", path, name: "z", recursive, focus: null }));
    await openFolder("/z");
    expect(searchDupCancel).toHaveBeenCalledTimes(1);
    expect(useSearch.getState().dupRunning).toBe(false);
  });

  it("查重进行中开始别的搜索：先取消后端的查重", async () => {
    searchDup.mockImplementation(() => new Promise<RootInfo>(() => {}));
    void actions.enterDupSession(3, "exact");
    await vi.advanceTimersByTimeAsync(0);
    searchOpen.mockImplementation(async () => ({ root: { generation: 10, kind: "search", path: "", name: "s", recursive: true, focus: null }, pending: 0, offline: 0 }));
    await actions.enterSession({ text: "a", scope: { kind: "all" } } as never, "s");
    expect(searchDupCancel).toHaveBeenCalledTimes(1);
  });

  it("没有查重在跑时，打开文件夹不调 searchDupCancel", async () => {
    openPath.mockImplementationOnce(async (path: string, recursive: boolean) => ({ generation: 9, kind: "folder", path, name: "z", recursive, focus: null }));
    await openFolder("/z");
    expect(searchDupCancel).not.toHaveBeenCalled();
  });

  it("再次查重：不发 searchDupCancel，旧运行的进度与被取代的结果不影响新的一次", async () => {
    let rejectOld!: (e: unknown) => void;
    searchDup.mockImplementationOnce(() => new Promise<RootInfo>((_r, rej) => { rejectOld = rej; }));
    const first = actions.enterDupSession(3, "exact");
    await vi.advanceTimersByTimeAsync(0);
    searchDup.mockImplementationOnce(async (_l, _m, _n, _s, onEvent: Ev) => dupRoot(onEvent));
    const second = actions.enterDupSession(3, "near");
    await vi.advanceTimersByTimeAsync(0);
    expect(searchDupCancel).not.toHaveBeenCalled();
    rejectOld({ code: "superseded" });
    await Promise.all([first, second]);
    expect(useCatalog.getState().root?.kind).toBe("search");
    expect(useSearch.getState().dup).toBe(true);
    expect(useSearch.getState().dupRunning).toBe(false);
    expect(useToast.getState().current).toBeNull();
  });

  it("进入前有查询与筛选条：进入后查询为空、筛选条收起；F5 不发 searchUpdate、不改排序", async () => {
    searchQuery.mockResolvedValue({ items: [], pending: 0, offline: 0 });
    useSearch.getState().setQuery({ text: "cat", scope: { kind: "folder" } } as never);
    searchDup.mockImplementation(async (_l, _m, _n, _s, onEvent: Ev) => dupRoot(onEvent));
    await actions.enterDupSession(3, "exact");
    const s = useSearch.getState();
    expect(s.query.text).toBe("");
    expect(s.active).toBe(false);
    expect(s.barOpen).toBe(false);
    expect(s.mode).toBe("session");
    expect(useCatalog.getState().root?.kind).toBe("search");
    const sortBefore = useListView.getState().sort;
    await actions.refreshSearch();
    expect(searchUpdate).not.toHaveBeenCalled();
    expect(useListView.getState().sort).toBe(sortBefore);
    // 清除仍回到原文件夹
    openPath.mockImplementationOnce(async (path: string, recursive: boolean) => ({ generation: 8, kind: "folder", path, name: "r", recursive, focus: null }));
    await actions.clearSearch();
    expect(useCatalog.getState().root?.path).toBe("/r");
  });
});
