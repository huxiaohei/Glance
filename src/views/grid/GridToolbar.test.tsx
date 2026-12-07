// @vitest-environment jsdom
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { openFolder, openRecent } from "../../app/openFolder";
import { popup } from "../../app/nativeMenu";
import { useRecents } from "../../stores/recents";
import { libraryAdd, recentsList } from "../../ipc/api";
import { useLibrary } from "../../stores/library";
import { useCatalog } from "../../stores/catalog";
import { useListView } from "../../stores/listView";
import { t } from "../../i18n";
import { useBasket } from "../../stores/basket";
import { topView, useNav } from "../../stores/nav";
import { useHelp } from "../../app/useKeyboard";
import GridToolbar from "./GridToolbar";
import { registerCommands } from "../../app/commands";
import { useGridCtx } from "../../stores/gridCtx";
import { useSelection } from "../../stores/selection";
import { useBatch } from "../../stores/batch";
import { useSearch, type Stash } from "../../stores/search";

vi.mock("../../app/openFolder", () => ({
  openFolder: vi.fn(),
  pickAndOpenFolder: vi.fn(),
  openRecent: vi.fn(),
}));

vi.mock("../../app/nativeMenu", () => ({ popup: vi.fn() }));
vi.mock("../../ipc/api");

describe("GridToolbar", () => {
  beforeEach(() => {
    vi.mocked(openFolder).mockResolvedValue("unreadable");
    useCatalog.setState({
      root: { generation: 1, kind: "folder", path: "/p", name: "p", recursive: false, focus: null },
    });
    useListView.setState({ includeSubdirs: false });
  });

  it("打开“包含子目录”触发重扫；重扫失败时开关恢复为关", async () => {
    render(<GridToolbar />);
    fireEvent.click(screen.getByRole("checkbox"));
    expect(openFolder).toHaveBeenCalledWith("/p", true, { sort: "name", groupBy: "dir" });
    await waitFor(() => expect(useListView.getState().includeSubdirs).toBe(false));
  });

  it("按天分组且按大小排序时勾“包含子目录”：重开时带上当前的分组方式与排序", async () => {
    useListView.setState({ groupBy: "day", sort: "size" });
    render(<GridToolbar />);
    fireEvent.click(screen.getByRole("checkbox"));
    expect(openFolder).toHaveBeenCalledWith("/p", true, { sort: "size", groupBy: "day" });
    await waitFor(() => expect(useListView.getState().includeSubdirs).toBe(false));
  });

  it("不再渲染打开失败的文字（改由提示条显示）", async () => {
    const { container } = render(<GridToolbar />);
    fireEvent.click(screen.getByRole("checkbox"));
    await waitFor(() => expect(useListView.getState().includeSubdirs).toBe(false));
    expect(container.textContent).not.toContain(t("error.unreadable"));
    expect(container.querySelector(".grid-error")).toBeNull();
  });

  it("目录名是按钮，点击后立刻用已有的最近目录弹出菜单，并在后台重新读取", async () => {
    const other = { path: "/q", name: "q", count: null, thumbs: [], pinned: false, exists: true, sort: null, includeSubdirs: null, groupBy: null };
    vi.mocked(popup).mockReset();
    vi.mocked(popup).mockResolvedValue(undefined);
    vi.mocked(recentsList).mockReset();
    vi.mocked(recentsList).mockReturnValue(new Promise(() => {}));   // 后台读取一直不返回
    useRecents.setState({ list: [other] });
    render(<GridToolbar />);
    const btn = screen.getByRole("button", { name: "p" });
    expect(btn.className).toContain("grid-root");
    expect(btn.getAttribute("title")).toBe("/p");
    fireEvent.click(btn);
    await waitFor(() => expect(popup).toHaveBeenCalled());
    expect(recentsList).toHaveBeenCalledTimes(1);
    const nodes = vi.mocked(popup).mock.calls[0][0];
    expect(nodes.map((n) => (n.kind === "item" ? n.label : "|"))).toEqual(["q — /q", "|", t("grid.openOther"), "|", t("annot.makeLibrary")]);
  });

  describe("目录名菜单里的素材库一项", () => {
    beforeEach(() => {
      vi.mocked(popup).mockReset();
      vi.mocked(popup).mockResolvedValue(undefined);
      vi.mocked(recentsList).mockReturnValue(new Promise(() => {}));
      useRecents.setState({ list: [] });
    });
    afterEach(() => useLibrary.setState({ libraries: [], rootLibs: [] }));
    const lastItem = async () => {
      render(<GridToolbar />);
      fireEvent.click(screen.getByRole("button", { name: "p" }));
      await waitFor(() => expect(popup).toHaveBeenCalled());
      const nodes = vi.mocked(popup).mock.calls[0][0];
      return nodes[nodes.length - 1] as { kind: "item"; label: string; enabled: boolean; run(): void };
    };

    it("不是素材库：“设为素材库”，点击登记当前根目录", async () => {
      vi.mocked(libraryAdd).mockResolvedValue({ id: 1, name: "p", path: "/p", count: null, state: "ready", isDefault: true, thumbs: [] });
      useLibrary.setState({ libraries: [], rootLibs: [] });
      const item = await lastItem();
      expect(item.label).toBe(t("annot.makeLibrary"));
      expect(item.enabled).toBe(true);
      await act(async () => item.run());
      expect(libraryAdd).toHaveBeenCalledWith({ kind: "root" });
    });

    it("已在素材库里：显示“素材库：X”，不可点", async () => {
      useLibrary.setState({
        libraries: [{ id: 4, name: "参考", path: "/p", count: 1, state: "ready", isDefault: true, thumbs: [] }],
        rootLibs: [{ id: 4, rel: "" }],
      });
      const item = await lastItem();
      expect(item.label).toBe(t("menu.libraryOf", { name: "参考" }));
      expect(item.enabled).toBe(false);
    });
  });

  it("“?”按钮打开帮助", () => {
    useHelp.setState({ open: false });
    render(<GridToolbar />);
    fireEvent.click(screen.getByRole("button", { name: t("help.open") }));
    expect(useHelp.getState().open).toBe(true);
    useHelp.setState({ open: false });
  });

  it("排序与大小控件有 aria-label", () => {
    render(<GridToolbar />);
    expect(screen.getByRole("combobox", { name: t("toolbar.sort") })).toBeTruthy();
    expect(screen.getByRole("slider", { name: t("toolbar.size") })).toBeTruthy();
  });

  it("“对比 · N”按钮：篮空时禁用，N=2 时显示并可进入对比；点击后不留焦点", () => {
    useBasket.setState({ order: [], items: new Map(), missing: new Set() });
    useNav.getState().reset();
    const { rerender } = render(<GridToolbar />);
    const btn0 = screen.getByRole("button", { name: t("basket.button", { n: 0 }) }) as HTMLButtonElement;
    expect(btn0.disabled).toBe(true);
    useBasket.setState({ order: [1, 2] });
    rerender(<GridToolbar />);
    const btn = screen.getByRole("button", { name: t("basket.button", { n: 2 }) }) as HTMLButtonElement;
    expect(btn.textContent).toBe(t("basket.button", { n: 2 }));
    expect(btn.disabled).toBe(false);
    expect(fireEvent.mouseDown(btn)).toBe(false);
    fireEvent.click(btn);
    expect(topView().kind).toBe("compare");
  });

  describe("“批量压缩”按钮", () => {
    const list = (ids: number[]) => ({ ids, groups: [{ key: "", start: 0, count: ids.length, total: ids.length }], groupBy: "dir" as const });
    const btn = () => screen.getByRole("button", { name: t("toolbar.compress") }) as HTMLButtonElement;
    beforeEach(() => {
      useSelection.getState().clear();
      useBatch.setState({ job: null, progress: null });
      useCatalog.setState({ entries: new Map() });
    });

    it("常驻显示；没选中时提示处理全部，点击执行 grid.batchCompress", () => {
      const run = vi.fn();
      const off = registerCommands([{ id: "grid.batchCompress", title: "cmd.grid.batchCompress", category: "cmd.cat.edit", keys: [], views: ["grid"], run }]);
      useGridCtx.setState({ list: list([1, 2, 3]) });
      render(<GridToolbar />);
      expect(btn().textContent).toBe(t("toolbar.compress"));
      expect(btn().title).toBe(t("toolbar.compress.all", { n: 3 }));
      expect(btn().disabled).toBe(false);
      fireEvent.click(btn());
      expect(run).toHaveBeenCalledTimes(1);
      off();
    });

    it("有选中时提示处理选中的张数", () => {
      useGridCtx.setState({ list: list([1, 2, 3]) });
      useSelection.getState().set({ ids: new Set([1, 3]), focus: 3, anchor: 3 });
      render(<GridToolbar />);
      expect(btn().title).toBe(t("toolbar.compress.selected", { n: 2 }));
    });

    it("列表为空或批量进行中时禁用", () => {
      useGridCtx.setState({ list: list([]) });
      const { rerender } = render(<GridToolbar />);
      expect(btn().disabled).toBe(true);
      expect(btn().title).toBe(t("toolbar.compress.empty"));
      useGridCtx.setState({ list: list([1, 2]) });
      useBatch.setState({ job: 1, progress: { done: 0, total: 2, failed: 0 } });
      rerender(<GridToolbar />);
      expect(btn().disabled).toBe(true);
      expect(btn().title).toBe(t("batch.running"));
    });
  });

  describe("排序、分组与读取进度", () => {
    const sortSelect = () => screen.getByLabelText(t("toolbar.sort")) as HTMLSelectElement;
    const groupSelect = () => screen.getByLabelText(t("toolbar.groupBy")) as HTMLSelectElement;
    beforeEach(() => {
      useListView.setState({ sort: "size", groupBy: "dir" });
      useCatalog.setState({ metaReady: false, metaProgress: null });
    });

    it("排序下拉有四项，选拍摄时间调用 setSort", () => {
      render(<GridToolbar />);
      expect([...sortSelect().options].map((o) => o.textContent)).toEqual([
        t("sort.name"), t("sort.mtime"), t("sort.size"), t("sort.shotTime"),
      ]);
      fireEvent.change(sortSelect(), { target: { value: "shotTime" } });
      expect(useListView.getState().sort).toBe("shotTime");
    });

    it("按拍摄日期分组时排序下拉禁用并显示拍摄时间，底层 sort 不变；切回后恢复", () => {
      render(<GridToolbar />);
      expect([...groupSelect().options].map((o) => o.textContent)).toEqual([t("groupBy.dir"), t("groupBy.day")]);
      fireEvent.change(groupSelect(), { target: { value: "day" } });
      expect(useListView.getState().groupBy).toBe("day");
      expect(sortSelect().disabled).toBe(true);
      expect(sortSelect().value).toBe("shotTime");
      expect(useListView.getState().sort).toBe("size");
      fireEvent.change(groupSelect(), { target: { value: "dir" } });
      expect(sortSelect().disabled).toBe(false);
      expect(sortSelect().value).toBe("size");
    });

    it("按拍摄时间排序且没读完时显示进度，读完后消失", () => {
      useListView.setState({ sort: "shotTime" });
      useCatalog.setState({ metaReady: false, metaProgress: { done: 1200, total: 10000 } });
      render(<GridToolbar />);
      expect(screen.getByText(t("toolbar.readingShotTime", { done: 1200, total: 10000 }))).toBeTruthy();
      act(() => useCatalog.setState({ metaReady: true }));
      expect(screen.queryByText(t("toolbar.readingShotTime", { done: 1200, total: 10000 }))).toBeNull();
    });

    it("还没有任何进度、或排序与分组用不到拍摄时间时不显示", () => {
      useListView.setState({ sort: "shotTime" });
      const { container, rerender } = render(<GridToolbar />);
      const live = () => container.querySelector("span[aria-live]")!;
      expect(live().textContent).toBe("");
      useCatalog.setState({ metaProgress: { done: 1, total: 5 } });
      useListView.setState({ sort: "name", groupBy: "dir" });
      rerender(<GridToolbar />);
      expect(live().textContent).toBe("");
    });

    it("中文文字（字面断言）", async () => {
      const { setLanguage, locale } = await import("../../i18n");
      const prev = locale() as Parameters<typeof setLanguage>[0];
      setLanguage("zh-CN");
      try {
        useListView.setState({ sort: "shotTime" });
        useCatalog.setState({ metaProgress: { done: 1200, total: 10000 } });
        render(<GridToolbar />);
        expect(screen.getByText("正在读取拍摄时间 1200 / 10000")).toBeTruthy();
        expect([...sortSelect().options].map((o) => o.textContent)).toEqual(["文件名", "修改时间", "文件大小", "拍摄时间"]);
        expect(screen.getByLabelText("分组方式")).toBeTruthy();
        expect([...groupSelect().options].map((o) => o.textContent)).toEqual(["按目录", "按拍摄日期"]);
      } finally {
        setLanguage(prev);
      }
    });

    it("按日期分组时也显示进度；英文文字", async () => {
      useListView.setState({ groupBy: "day" });
      useCatalog.setState({ metaProgress: { done: 1200, total: 10000 } });
      const { setLanguage, locale } = await import("../../i18n");
      const prev = locale() as Parameters<typeof setLanguage>[0];
      setLanguage("en");
      try {
        render(<GridToolbar />);
        expect(screen.getByText("Reading dates 1200 / 10000")).toBeTruthy();
        expect([...sortSelect().options].map((o) => o.textContent)).toContain("Date taken");
        expect(screen.getByLabelText("Group by")).toBeTruthy();
        expect([...groupSelect().options].map((o) => o.textContent)).toEqual(["Folder", "Date taken"]);
      } finally {
        setLanguage(prev);
      }
    });
  });
});

describe("GridToolbar 在搜索会话里", () => {
  beforeEach(() => {
    vi.mocked(popup).mockReset();
    vi.mocked(popup).mockResolvedValue(undefined);
    vi.mocked(recentsList).mockReturnValue(new Promise(() => {}));
    useSearch.getState().reset();
    useCatalog.setState({
      root: { generation: 2, kind: "search", path: "", name: "搜索结果", recursive: true, focus: null },
    });
  });
  afterEach(() => useSearch.getState().reset());

  it("没有“包含子目录”复选框", () => {
    render(<GridToolbar />);
    expect(screen.queryByRole("checkbox")).toBeNull();
  });

  const stashOf = (path: string, name: string): Stash => ({
    root: { generation: 1, kind: "folder", path, name, recursive: false, focus: null },
    entries: new Map(),
    list: {
      sort: "name", groupBy: "dir", dirFilter: null, collapsed: new Set(), collapsedFor: "dir", includeSubdirs: false, fallbackSort: "name",
    },
    selection: { ids: [], focus: null, anchor: null },
    scrollTop: 0,
    treeVisible: true,
    metaReady: true,
  });

  it("根按钮显示暂存的文件夹名", () => {
    useSearch.setState({ stash: stashOf("/p", "原文件夹") });
    render(<GridToolbar />);
    expect(screen.getByRole("button", { name: "原文件夹" }).className).toContain("grid-root");
  });

  it("菜单里没有“设为素材库”与暂存的文件夹；选菜单项直接打开（打开时丢弃暂存），不先清空恢复", async () => {
    const recent = (path: string, name: string) =>
      ({ path, name, count: null, thumbs: [], pinned: false, exists: true, sort: null, includeSubdirs: null, groupBy: null });
    const other = recent("/q", "q");
    useRecents.setState({ list: [recent("/p", "原文件夹"), other] });
    useSearch.setState({ stash: stashOf("/p", "原文件夹") });
    const clear = vi.spyOn(useSearch.getState(), "clear");
    useSearch.setState({ clear });
    vi.mocked(openRecent).mockClear();
    render(<GridToolbar />);
    fireEvent.click(screen.getByRole("button", { name: "原文件夹" }));
    await waitFor(() => expect(popup).toHaveBeenCalled());
    const nodes = vi.mocked(popup).mock.calls[0][0];
    const labels = nodes.map((n) => (n.kind === "item" ? n.label : "|"));
    expect(labels).not.toContain(t("annot.makeLibrary"));
    expect(labels.some((l) => l.includes("— /p"))).toBe(false);
    const first = nodes[0] as { run(): void };
    first.run();
    expect(openRecent).toHaveBeenCalledWith(other);
    expect(clear).not.toHaveBeenCalled();
  });
});
