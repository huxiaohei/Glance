// @vitest-environment jsdom
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { showBlankMenu, showImageMenu } from "../../app/contextMenu";
import { pickAndOpenFolder } from "../../app/openFolder";
import { beginFollow, isFollowing, stepFollow, stopFollow } from "../../app/pasteFollow";
import { t } from "../../i18n";
import { useCatalog } from "../../stores/catalog";
import { rowIndexOf } from "../../lib/gridLayout";
import { selectOnly } from "../../lib/selection";
import { useGridCtx } from "../../stores/gridCtx";
import { useListView } from "../../stores/listView";
import { useSelection } from "../../stores/selection";
import { useNav } from "../../stores/nav";
import { useSearch } from "../../stores/search";
import { beginRestore, beginSearch } from "../../app/searchStash";
import { useThumbs } from "../../stores/thumbs";
import GridView from "./GridView";

vi.mock("../../ipc/api");
// 真实虚拟器，只把 scrollToIndex 换成可观察的替身（jsdom 里滚动本身看不出来）
const scrollToIndex = vi.hoisted(() => vi.fn());
vi.mock("@tanstack/react-virtual", async (importOriginal) => {
  const m = await importOriginal<typeof import("@tanstack/react-virtual")>();
  return {
    ...m,
    useVirtualizer: ((opts: Parameters<typeof m.useVirtualizer>[0]) => {
      const v = m.useVirtualizer(opts);
      v.scrollToIndex = scrollToIndex;
      return v;
    }) as typeof m.useVirtualizer,
  };
});
vi.mock("../../app/pasteFollow", async (importOriginal) => {
  const m = await importOriginal<typeof import("../../app/pasteFollow")>();
  return { ...m, stepFollow: vi.fn(m.stepFollow), stopFollow: vi.fn(m.stopFollow) };
});
vi.mock("../../app/contextMenu", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../app/contextMenu")>()),
  showBlankMenu: vi.fn(),
  showImageMenu: vi.fn(),
}));
vi.mock("../../app/openFolder", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../app/openFolder")>()),
  pickAndOpenFolder: vi.fn(),
}));

beforeEach(() => {
  useCatalog.getState().reset();
  useThumbs.getState().reset();
  useSelection.getState().clear();
  useListView.setState({ collapsed: new Set(), dirFilter: null, includeSubdirs: true });
  vi.mocked(pickAndOpenFolder).mockClear();
});

describe("GridView 空状态", () => {
  it("rootGone 时显示目录已被移走的说明与打开其他目录按钮", () => {
    const s = useCatalog.getState();
    s.begin({ generation: 1, kind: "folder", path: "/r", name: "r", recursive: true, focus: null });
    s.apply({ type: "batch", generation: 1, entries: [{ id: 1, relPath: "a.png", size: 1, mtimeMs: 1 }] });
    s.apply({ type: "done", generation: 1, total: 1 });
    render(<GridView />);
    expect(screen.queryByText(t("grid.rootGone"))).toBeNull();

    act(() => {
      useCatalog.getState().apply({ type: "removed", generation: 1, ids: [1] });
      useCatalog.getState().apply({ type: "rootGone", generation: 1 });
    });
    const note = screen.getByText(t("grid.rootGone"));
    expect(screen.queryByText(t("grid.empty"))).toBeNull();
    const emptyState = note.parentElement!;
    fireEvent.click(within(emptyState).getByRole("button", { name: t("grid.openOther") }));
    expect(pickAndOpenFolder).toHaveBeenCalledTimes(1);
  });
});

describe("GridView 读完拍摄时间后的自动重排", () => {
  let restore: (() => void)[] = [];
  const stubSize = (prop: "clientWidth" | "clientHeight", value: number) => {
    const desc = Object.getOwnPropertyDescriptor(Element.prototype, prop)!;
    Object.defineProperty(Element.prototype, prop, { configurable: true, get: () => value });
    restore.push(() => Object.defineProperty(Element.prototype, prop, desc));
  };
  afterEach(() => {
    for (const r of restore) r();
    restore = [];
  });

  /** 打开 30 张图，shot 时间与文件名次序相反（读完后排序会变）；返回渲染结果。 */
  const setup = (sort: "name" | "shotTime", focus: number | null) => {
    stubSize("clientWidth", 600);
    stubSize("clientHeight", 400);
    useListView.setState({ sort, fallbackSort: "name", groupBy: "dir" });
    const c = useCatalog.getState();
    c.begin({ generation: 1, kind: "folder", path: "/p", name: "p", recursive: true, focus: null });
    const ids = Array.from({ length: 30 }, (_, i) => i + 1);
    c.apply({ type: "batch", generation: 1, entries: ids.map((id) => ({ id, relPath: `${id}.jpg`, size: 1, mtimeMs: 1 })) });
    c.apply({ type: "done", generation: 1, total: 30 });
    if (focus !== null) useSelection.getState().set(selectOnly(focus));
    scrollToIndex.mockClear();
    return render(<GridView />);
  };
  const finish = (generation = 1) => act(() => {
    const c = useCatalog.getState();
    c.apply({
      type: "dims", generation,
      items: Array.from({ length: 30 }, (_, i) => ({ id: i + 1, w: 10, h: 10, shot: (100 - i) * 86400000 })),
    });
    c.apply({ type: "metaProgress", generation, done: 30, total: 30, finished: true });
  });
  const revealedTo = (id: number) => {
    const row = rowIndexOf(useGridCtx.getState().layout, id);
    return row >= 0 && scrollToIndex.mock.calls.filter(([i, o]) => i === row && o?.align === "auto").length;
  };

  it("按拍摄时间排序、读完时列表换了：对焦点图 reveal 恰一次", () => {
    setup("shotTime", 5);
    finish();
    expect(useCatalog.getState().metaReady).toBe(true);
    expect(revealedTo(5)).toBe(1);
  });

  it("没有焦点图：不 reveal，滚动位置不动", () => {
    const { container } = setup("shotTime", null);
    expect(container.querySelector(".grid-scroll")).not.toBeNull();
    finish();
    expect(scrollToIndex).not.toHaveBeenCalled();
  });

  it("读完后用户再切排序：不 reveal", () => {
    setup("shotTime", 5);
    finish();
    scrollToIndex.mockClear();
    act(() => useListView.getState().setSort("size"));
    expect(scrollToIndex).not.toHaveBeenCalled();
  });

  it("读完时生效排序没变（按文件名）：列表没换，不 reveal", () => {
    setup("name", 5);
    finish();
    expect(useCatalog.getState().metaReady).toBe(true);
    expect(scrollToIndex).not.toHaveBeenCalled();
  });

  it("读完之后条目增删使列表换了：不 reveal", () => {
    setup("shotTime", 5);
    finish();
    scrollToIndex.mockClear();
    act(() => {
      useCatalog.getState().apply({
        type: "batch", generation: 1,
        entries: [{ id: 31, relPath: "31.jpg", size: 1, mtimeMs: 1 }],
      });
    });
    expect(useGridCtx.getState().list.ids).toContain(31);
    expect(scrollToIndex).not.toHaveBeenCalled();
  });

  it("换目录后新目录再读完：按新目录的焦点 reveal 恰一次，旧 generation 的读完不触发", () => {
    setup("shotTime", 5);
    finish();
    expect(revealedTo(5)).toBe(1);
    // 目录 B：新 generation，条目 id 从 101 起
    act(() => {
      const c = useCatalog.getState();
      c.begin({ generation: 2, kind: "folder", path: "/q", name: "q", recursive: true, focus: null });
      c.apply({
        type: "batch", generation: 2,
        entries: Array.from({ length: 30 }, (_, i) => ({ id: 101 + i, relPath: `${i}.jpg`, size: 1, mtimeMs: 1 })),
      });
      c.apply({ type: "done", generation: 2, total: 30 });
      useSelection.getState().set(selectOnly(110));
    });
    scrollToIndex.mockClear();
    // 旧 generation 的迟到事件：丢弃，不触发
    act(() => useCatalog.getState().apply({ type: "metaProgress", generation: 1, done: 30, total: 30, finished: true }));
    expect(useCatalog.getState().metaReady).toBe(false);
    expect(scrollToIndex).not.toHaveBeenCalled();
    act(() => {
      const c = useCatalog.getState();
      c.apply({
        type: "dims", generation: 2,
        items: Array.from({ length: 30 }, (_, i) => ({ id: 101 + i, w: 10, h: 10, shot: (100 - i) * 86400000 })),
      });
      c.apply({ type: "metaProgress", generation: 2, done: 30, total: 30, finished: true });
    });
    expect(useCatalog.getState().metaReady).toBe(true);
    expect(revealedTo(110)).toBe(1);
    expect(scrollToIndex).toHaveBeenCalledTimes(1);
  });
});

describe("GridView 粘贴后跟随", () => {
  let restore: (() => void)[] = [];
  const stubSize = (prop: "clientWidth" | "clientHeight", value: number) => {
    const desc = Object.getOwnPropertyDescriptor(Element.prototype, prop)!;
    Object.defineProperty(Element.prototype, prop, { configurable: true, get: () => value });
    restore.push(() => Object.defineProperty(Element.prototype, prop, desc));
  };
  afterEach(() => {
    stopFollow();
    for (const r of restore) r();
    restore = [];
  });
  const entry = (id: number) => ({ id, relPath: `${id}.jpg`, size: 1, mtimeMs: 1 });
  const setup = () => {
    stubSize("clientWidth", 600);
    stubSize("clientHeight", 400);
    useListView.setState({ sort: "name", fallbackSort: "name", groupBy: "dir" });
    const c = useCatalog.getState();
    c.begin({ generation: 1, kind: "folder", path: "/p", name: "p", recursive: true, focus: null });
    c.apply({ type: "batch", generation: 1, entries: Array.from({ length: 30 }, (_, i) => entry(i + 1)) });
    c.apply({ type: "done", generation: 1, total: 30 });
    const r = render(<GridView />);
    scrollToIndex.mockClear();
    vi.mocked(stepFollow).mockClear();
    vi.mocked(stopFollow).mockClear();
    return r;
  };

  it("滚轮与指针按下调 stopFollow", () => {
    const { container } = setup();
    const scroller = container.querySelector(".grid-scroll")!;
    fireEvent.wheel(scroller);
    expect(stopFollow).toHaveBeenCalledTimes(1);
    fireEvent.pointerDown(scroller);
    expect(stopFollow).toHaveBeenCalledTimes(2);
  });

  it("条目变化（含只补尺寸）时调 stepFollow，传入当时的条目与列表", () => {
    setup();
    act(() => useCatalog.getState().apply({ type: "batch", generation: 1, entries: [entry(40)] }));
    expect(stepFollow).toHaveBeenCalled();
    const [entries, list] = vi.mocked(stepFollow).mock.lastCall!;
    expect(entries.has(40)).toBe(true);
    expect(list.ids).toContain(40);
    vi.mocked(stepFollow).mockClear();
    act(() => useCatalog.getState().apply({ type: "dims", generation: 1, items: [{ id: 40, w: 10, h: 10 }] }));
    expect(stepFollow).toHaveBeenCalledTimes(1);
  });

  it("新条目进来后：选中它并滚到它所在的行（reveal 用的是包含新 id 的布局）", () => {
    setup();
    beginFollow([0]);
    expect(isFollowing()).toBe(true);
    // id 0 名为 "0.jpg"，排在最前面会把其他图往后挤
    act(() => useCatalog.getState().apply({ type: "batch", generation: 1, entries: [entry(0)] }));
    const row = rowIndexOf(useGridCtx.getState().layout, 0);
    expect(row).toBeGreaterThanOrEqual(0);
    expect([...useSelection.getState().ids]).toEqual([0]);
    expect(useSelection.getState().focus).toBe(0);
    expect(scrollToIndex).toHaveBeenCalledWith(row, { align: "auto" });
  });

  it("排在末尾的新条目：滚到末尾那一行", () => {
    setup();
    beginFollow([99]);
    act(() => useCatalog.getState().apply({ type: "batch", generation: 1, entries: [entry(99)] }));
    const layout = useGridCtx.getState().layout;
    const row = rowIndexOf(layout, 99);
    expect(row).toBe(layout.rows.length - 1);
    expect(scrollToIndex).toHaveBeenLastCalledWith(row, { align: "auto" });
  });
});

describe("GridView 空白处右键菜单", () => {
  let restore: (() => void)[] = [];
  const stubSize = (prop: "clientWidth" | "clientHeight", value: number) => {
    const desc = Object.getOwnPropertyDescriptor(Element.prototype, prop)!;
    Object.defineProperty(Element.prototype, prop, { configurable: true, get: () => value });
    restore.push(() => Object.defineProperty(Element.prototype, prop, desc));
  };
  afterEach(() => {
    for (const r of restore) r();
    restore = [];
    vi.mocked(showBlankMenu).mockClear();
    vi.mocked(showImageMenu).mockClear();
  });
  const open = (count: number) => {
    stubSize("clientWidth", 600);
    stubSize("clientHeight", 400);
    const c = useCatalog.getState();
    c.begin({ generation: 1, kind: "folder", path: "/p", name: "p", recursive: true, focus: null });
    const entries = Array.from({ length: count }, (_, i) => ({ id: i + 1, relPath: `${i + 1}.jpg`, size: 1, mtimeMs: 1 }));
    c.apply({ type: "batch", generation: 1, entries });
    c.apply({ type: "done", generation: 1, total: count });
    return render(<GridView />);
  };

  it("滚动区空白处：弹空白菜单、阻止系统菜单、选中不变", () => {
    const { container } = open(3);
    act(() => useSelection.getState().set(selectOnly(2)));
    const ok = fireEvent.contextMenu(container.querySelector(".grid-scroll")!);
    expect(ok).toBe(false); // preventDefault 过
    expect(showBlankMenu).toHaveBeenCalledTimes(1);
    expect([...useSelection.getState().ids]).toEqual([2]);
  });

  it("分组标题上：同样算空白处", () => {
    const { container } = open(3);
    fireEvent.contextMenu(container.querySelector(".group-header")!);
    expect(showBlankMenu).toHaveBeenCalledTimes(1);
  });

  it("缩略图格子上：不弹空白菜单，仍走图片菜单", () => {
    const { container } = open(3);
    const cell = container.querySelector(".thumb-cell")!;
    expect(cell).not.toBeNull();
    fireEvent.contextMenu(cell);
    expect(showBlankMenu).not.toHaveBeenCalled();
    expect(showImageMenu).toHaveBeenCalledTimes(1);
  });

  it("空目录（只有 .grid-empty）：弹空白菜单", () => {
    const { container } = open(0);
    expect(container.querySelector(".grid-scroll")).toBeNull();
    const ok = fireEvent.contextMenu(container.querySelector(".grid-empty")!);
    expect(ok).toBe(false);
    expect(showBlankMenu).toHaveBeenCalledTimes(1);
  });
});

describe("GridView 搜索会话的进入与恢复", () => {
  let restore: (() => void)[] = [];
  const stubSize = (prop: "clientWidth" | "clientHeight", value: number) => {
    const desc = Object.getOwnPropertyDescriptor(Element.prototype, prop)!;
    Object.defineProperty(Element.prototype, prop, { configurable: true, get: () => value });
    restore.push(() => Object.defineProperty(Element.prototype, prop, desc));
  };
  afterEach(() => {
    for (const r of restore) r();
    restore = [];
    useSearch.getState().reset();
    useNav.getState().reset();
  });
  const entry = (id: number, dir = "") => ({ id, relPath: `${dir}${id}.jpg`, size: 1, mtimeMs: 1 });

  it("清空搜索后滚动位置、选中与焦点回到进入前，不对恢复的焦点进入单张视图", () => {
    stubSize("clientWidth", 600);
    stubSize("clientHeight", 400);
    useListView.setState({ sort: "name", fallbackSort: "name", groupBy: "dir" });
    const c = useCatalog.getState();
    c.begin({ generation: 1, kind: "folder", path: "/p", name: "p", recursive: true, focus: null });
    c.apply({ type: "batch", generation: 1, entries: Array.from({ length: 30 }, (_, i) => entry(i + 1)) });
    c.apply({ type: "done", generation: 1, total: 30 });
    const { container } = render(<GridView />);
    const scroller = container.querySelector(".grid-scroll") as HTMLElement;
    let top = 0;
    Object.defineProperty(scroller, "scrollTop", { configurable: true, get: () => top, set: (v: number) => { top = v; } });
    act(() => {
      scroller.scrollTop = 420;
      useSelection.getState().set({ ids: new Set([20, 21]), focus: 21, anchor: 20 });
    });

    act(() => {
      beginSearch(
        { generation: 2, kind: "search", path: "", name: "搜索结果", recursive: true, focus: null },
        { text: "x", scope: { kind: "all" } },
        { pending: 0, offline: 0 },
      );
      useCatalog.getState().apply({ type: "batch", generation: 2, entries: [entry(50, "库/"), entry(51, "库/")] });
      useCatalog.getState().apply({ type: "done", generation: 2, total: 2 });
    });
    expect(top).toBe(0);
    expect(container.querySelector(".grid-scroll")).toBe(scroller);
    const stash = useSearch.getState().stash!;
    expect(stash.scrollTop).toBe(420);

    useSearch.getState().clear();
    act(() => {
      // 后端带回了焦点（例如原先是打开图片进来的）：恢复时也不跟随它
      beginRestore({ generation: 3, kind: "folder", path: "/p", name: "p", recursive: true, focus: 21 }, stash);
    });
    expect(top).toBe(420);
    expect([...useSelection.getState().ids].sort()).toEqual([20, 21]);
    expect(useSelection.getState().focus).toBe(21);
    expect(useNav.getState().stack).toEqual([{ kind: "grid" }]);
    expect(useSearch.getState().stash).toBeNull();

    // 恢复之后扫描送来同样的条目：滚动位置不再变
    act(() => {
      useCatalog.getState().apply({ type: "batch", generation: 3, entries: Array.from({ length: 30 }, (_, i) => entry(i + 1)) });
      useCatalog.getState().apply({ type: "done", generation: 3, total: 30 });
    });
    expect(top).toBe(420);
    expect(useNav.getState().stack).toEqual([{ kind: "grid" }]);
  });

  it("搜索结果为空时显示“没有找到”，不显示“打开其他文件夹”", () => {
    const c = useCatalog.getState();
    c.begin({ generation: 1, kind: "folder", path: "/p", name: "p", recursive: true, focus: null });
    c.apply({ type: "done", generation: 1, total: 0 });
    useSearch.getState().setQuery({ text: "zzz", scope: { kind: "folder" } });
    render(<GridView />);
    expect(screen.getByText(t("search.status.none"))).toBeTruthy();
    expect(screen.queryByText(t("grid.empty"))).toBeNull();
  });
});
