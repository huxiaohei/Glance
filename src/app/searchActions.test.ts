// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { RootInfo, SearchQuery, SearchQueryResult } from "../ipc/types";
import { emptyQuery } from "../lib/searchQuery";
import { toImageEntry } from "../lib/deriveList";

const searchQuery = vi.fn();
vi.mock("../ipc/api", () => ({ searchQuery: (...a: unknown[]) => searchQuery(...a) }));

const actions = await import("./searchActions");
const { useSearch } = await import("../stores/search");
const { useCatalog } = await import("../stores/catalog");
const { useListView } = await import("../stores/listView");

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
    actions.runSearch(q("a"));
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

  it("非文件夹范围不走原地", async () => {
    actions.runSearch({ text: "a", scope: { kind: "all" } });
    await flush();
    expect(searchQuery).not.toHaveBeenCalled();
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
    actions.runSearch(q("a"));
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

  it("改查询整份重算", async () => {
    await first();
    searchQuery.mockResolvedValue(result([3]));
    useSearch.getState().setQuery(q("ab"));
    await vi.advanceTimersByTimeAsync(300);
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
    actions.runSearch(q("a"));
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
    actions.runSearch(q("a"));
    await flush();
    useCatalog.getState().begin(root(2));
    setEntries([1, 2, 3]);
    expect(useSearch.getState().inPlace!.ids.size).toBe(0);
    searchQuery.mockResolvedValue(result([3]));
    await vi.advanceTimersByTimeAsync(300);
    expect([...useSearch.getState().inPlace!.ids]).toEqual([3]);
    expect(searchQuery.mock.calls[searchQuery.mock.calls.length - 1][2]).toBe(2);
  });
});

describe("查询失败", () => {
  it("有上次结果时保留它", async () => {
    searchQuery.mockResolvedValue(result([1, 2]));
    useSearch.getState().setQuery(q("a"));
    actions.runSearch(q("a"));
    await flush();
    searchQuery.mockRejectedValue("boom");
    actions.refreshSearch();
    await flush();
    expect([...useSearch.getState().inPlace!.ids]).toEqual([1, 2]);
  });

  it("没有结果时落成明确的空结果，不留 null", async () => {
    searchQuery.mockRejectedValue("boom");
    useSearch.getState().setQuery(q("a"));
    actions.runSearch(q("a"));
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
    actions.runSearch(q("a"));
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
