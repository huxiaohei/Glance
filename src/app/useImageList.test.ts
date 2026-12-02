import { beforeEach, describe, expect, it } from "vitest";
import { useCatalog } from "../stores/catalog";
import { toImageEntry } from "../lib/deriveList";
import { useListView } from "../stores/listView";
import { useSearch } from "../stores/search";
import { getImageList } from "./useImageList";

const w = (id: number) => ({ id, relPath: `${id}.png`, size: 1, mtimeMs: 1 });

beforeEach(() => {
  useCatalog.getState().reset();
  useListView.setState({ sort: "name", includeSubdirs: true, dirFilter: null, collapsed: new Set() });
});

describe("getImageList", () => {
  it("输入不变时返回同一个对象；条目集合或排序变化后重新派生", () => {
    useCatalog.getState().begin({ generation: 1, kind: "folder", path: "/r", name: "r", recursive: true, focus: null });
    useCatalog.getState().apply({ type: "batch", generation: 1, entries: [w(2), w(1)] });
    const a = getImageList();
    expect(a.ids).toEqual([1, 2]);
    expect(getImageList()).toBe(a);
    // 尺寸补全不改变 listVersion：仍是同一个对象
    useCatalog.getState().apply({ type: "dims", generation: 1, items: [{ id: 1, w: 10, h: 10 }] });
    expect(getImageList()).toBe(a);

    useCatalog.getState().apply({ type: "batch", generation: 1, entries: [w(3)] });
    const b = getImageList();
    expect(b).not.toBe(a);
    expect(b.ids).toEqual([1, 2, 3]);

    useListView.getState().setSort("size");
    expect(getImageList()).not.toBe(b);
  });
});

describe("getImageList 的生效规则", () => {
  const ws = (id: number, relPath: string) => ({ id, relPath, size: 1, mtimeMs: 1 });
  const begin = (generation = 1) => useCatalog.getState().begin({ generation, kind: "folder", path: "/r", name: "r", recursive: true, focus: null });
  const finish = (generation = 1) =>
    useCatalog.getState().apply({ type: "metaProgress", generation, done: 3, total: 3, finished: true });
  const dims = (items: { id: number; shot?: number }[], generation = 1) =>
    useCatalog.getState().apply({ type: "dims", generation, items });

  beforeEach(() => {
    useListView.setState({ ...useListView.getInitialState(), collapsed: new Set() }, true);
  });

  it("选了拍摄时间但没读完：列表仍按 fallbackSort；读完后换一次对象并按拍摄时间序", () => {
    begin();
    useCatalog.getState().apply({ type: "batch", generation: 1, entries: [ws(1, "a.png"), ws(2, "b.png"), ws(3, "c.png")] });
    useListView.getState().setSort("shotTime");
    const a = getImageList();
    expect(a.ids).toEqual([1, 2, 3]);                     // fallbackSort = name
    dims([{ id: 1, shot: 1000 }]); dims([{ id: 3, shot: 3000 }, { id: 2, shot: 2000 }]);
    expect(getImageList()).toBe(a);                        // 读取期间同一个对象
    finish();
    const b = getImageList();
    expect(b).not.toBe(a);
    expect(b.ids).toEqual([3, 2, 1]);
    expect(getImageList()).toBe(b);
  });

  it("选了按天但没读完：groups 的 key 是目录；读完后 groupBy 为 day", () => {
    begin();
    useCatalog.getState().apply({ type: "batch", generation: 1, entries: [ws(1, "x/a.png"), ws(2, "b.png")] });
    useListView.getState().setGroupBy("day");
    expect(getImageList().groupBy).toBe("dir");
    expect(getImageList().groups.map((g) => g.key)).toEqual(["", "x"]);
    dims([{ id: 1, shot: 1000 }, { id: 2, shot: 2000 }]);
    finish();
    expect(getImageList().groupBy).toBe("day");
  });

  it("读取期间折叠了目录组 a，读完切到按天：没有任何组是折叠的", () => {
    begin();
    useCatalog.getState().apply({ type: "batch", generation: 1, entries: [ws(1, "a/1.png"), ws(2, "b/2.png")] });
    useListView.getState().setGroupBy("day");
    useListView.getState().toggleCollapsed("a", "dir");
    expect(getImageList().groups.find((g) => g.key === "a")!.count).toBe(0);
    dims([{ id: 1, shot: 1000 }, { id: 2, shot: 2000 }]);
    finish();
    const l = getImageList();
    expect(l.groupBy).toBe("day");
    expect(l.groups.every((g) => g.count === g.total)).toBe(true);
  });

  it("读取到一半把排序改回文件名，之后 finished 到达：列表对象不变", () => {
    begin();
    useCatalog.getState().apply({ type: "batch", generation: 1, entries: [ws(1, "a.png"), ws(2, "b.png")] });
    useListView.getState().setSort("shotTime");
    getImageList();
    useListView.getState().setSort("name");
    const a = getImageList();
    finish();
    expect(getImageList()).toBe(a);
  });

  it("读取到一半换目录：旧 generation 的 finished 不让新目录的列表变成拍摄时间序", () => {
    begin(1);
    useListView.getState().setSort("shotTime");
    begin(2);
    useCatalog.getState().apply({ type: "batch", generation: 2, entries: [ws(1, "a.png"), ws(2, "b.png")] });
    dims([{ id: 1, shot: 1000 }, { id: 2, shot: 2000 }], 2);
    const a = getImageList();
    expect(a.ids).toEqual([1, 2]);
    finish(1);
    expect(getImageList()).toBe(a);
    expect(getImageList().ids).toEqual([1, 2]);
  });
});

describe("getImageList：原地过滤", () => {
  it("只留结果集合内的图，换结果就换列表对象", () => {
    useSearch.getState().reset();
    useListView.setState(useListView.getInitialState(), true);
    const entries = new Map([1, 2, 3].map((id) => [id, toImageEntry(w(id))] as const));
    useCatalog.setState({ entries, listVersion: 100 });
    expect(getImageList().ids).toEqual([1, 2, 3]);
    useSearch.getState().setMode("inPlace");
    useSearch.getState().setInPlace({ ids: new Set([2, 3]), score: new Map([[2, 0.1], [3, 0.9]]), pending: 0, offline: 0 });
    useListView.getState().setSearchSort("relevance");
    const filtered = getImageList();
    expect(filtered.ids).toEqual([3, 2]);
    expect(getImageList()).toBe(filtered);
    useSearch.getState().setInPlace({ ids: new Set([2, 3]), score: new Map([[2, 0.9], [3, 0.1]]), pending: 0, offline: 0 });
    expect(getImageList().ids).toEqual([2, 3]);
    useSearch.getState().reset();
  });
});
