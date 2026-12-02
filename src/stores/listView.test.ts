import { beforeEach, expect, it } from "vitest";
import { useListView } from "./listView";

beforeEach(() => useListView.setState(useListView.getInitialState(), true));

it("默认值", () => {
  expect(useListView.getState()).toMatchObject({
    sort: "name", includeSubdirs: true, dirFilter: null, cell: 160, treeVisible: true });
  expect(useListView.getState().collapsed.size).toBe(0);
});

it("格子大小取整并夹到范围内", () => {
  const s = useListView.getState();
  s.setCell(50);  expect(useListView.getState().cell).toBe(96);
  s.setCell(999); expect(useListView.getState().cell).toBe(320);
  s.setCell(200.6); expect(useListView.getState().cell).toBe(201);
});

it("折叠可切换，且每次换新集合", () => {
  const s = useListView.getState();
  const before = useListView.getState().collapsed;
  s.toggleCollapsed("蜀国", "dir");
  expect(useListView.getState().collapsed.has("蜀国")).toBe(true);
  expect(useListView.getState().collapsed).not.toBe(before);
  s.toggleCollapsed("蜀国", "dir");
  expect(useListView.getState().collapsed.has("蜀国")).toBe(false);
});

it("换根目录时清空筛选和折叠，保留排序和格子大小", () => {
  const s = useListView.getState();
  s.setSort("size"); s.setCell(240); s.setDirFilter("蜀国"); s.toggleCollapsed("魏国", "dir");
  s.resetForNewRoot(false);
  expect(useListView.getState()).toMatchObject({
    sort: "size", cell: 240, dirFilter: null, includeSubdirs: false });
  expect(useListView.getState().collapsed.size).toBe(0);
});

it("setSort 记下最近一次不是拍摄时间的排序；分组方式不改写排序", () => {
  const s = useListView.getState();
  s.setSort("size"); s.setSort("shotTime");
  expect(useListView.getState()).toMatchObject({ sort: "shotTime", fallbackSort: "size" });
  s.setGroupBy("day");
  expect(useListView.getState()).toMatchObject({ sort: "shotTime", groupBy: "day", fallbackSort: "size" });
});

it("换根目录复位分组方式与折叠；fallbackSort 取当前排序，当前是拍摄时间则取 name", () => {
  const s = useListView.getState();
  s.setSort("size"); s.setGroupBy("day"); s.toggleCollapsed("2026-11-03", "day");
  s.resetForNewRoot(true);
  expect(useListView.getState()).toMatchObject({ sort: "size", groupBy: "dir", fallbackSort: "size", collapsedFor: "dir" });
  expect(useListView.getState().collapsed.size).toBe(0);

  s.setSort("shotTime");
  s.resetForNewRoot(true);
  expect(useListView.getState()).toMatchObject({ sort: "shotTime", fallbackSort: "name" });
});

it("折叠集合属于另一种分组时，先清空再加入并改归属", () => {
  const s = useListView.getState();
  s.toggleCollapsed("a", "dir");
  expect(useListView.getState().collapsedFor).toBe("dir");
  s.toggleCollapsed("2026-11-03", "day");
  expect([...useListView.getState().collapsed]).toEqual(["2026-11-03"]);
  expect(useListView.getState().collapsedFor).toBe("day");
});

it("resetForNewRoot 带 sort：一并设排序，fallbackSort 取该排序；是拍摄时间则取 name", () => {
  const s = useListView.getState();
  s.setSort("size");
  s.resetForNewRoot(true, "shotTime");
  expect(useListView.getState()).toMatchObject({ sort: "shotTime", fallbackSort: "name" });
  s.resetForNewRoot(true, "mtime");
  expect(useListView.getState()).toMatchObject({ sort: "mtime", fallbackSort: "mtime" });
});

it("搜索排序：进入时记下原排序，null 时恢复", () => {
  const s = useListView.getState();
  s.setSort("mtime");
  s.setSearchSort("relevance");
  expect(useListView.getState()).toMatchObject({ sort: "relevance", sortBeforeSearch: "mtime" });
  s.setSearchSort("similarity");   // 换种搜索排序不覆盖原排序
  expect(useListView.getState()).toMatchObject({ sort: "similarity", sortBeforeSearch: "mtime" });
  s.setSearchSort(null);
  expect(useListView.getState()).toMatchObject({ sort: "mtime", sortBeforeSearch: null });
  s.setSearchSort(null);           // 没进入过，不动
  expect(useListView.getState().sort).toBe("mtime");
});

it("搜索中用户自己改排序后，清空搜索不再覆盖", () => {
  const s = useListView.getState();
  s.setSearchSort("relevance");
  s.setSort("size");
  s.setSearchSort(null);
  expect(useListView.getState().sort).toBe("size");
});

it("新目录不沿用搜索排序", () => {
  const s = useListView.getState();
  s.setSort("size");
  s.setSearchSort("relevance");
  s.resetForNewRoot(true);
  expect(useListView.getState()).toMatchObject({ sort: "size", sortBeforeSearch: null });
});
