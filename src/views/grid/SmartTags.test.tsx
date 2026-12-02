// @vitest-environment jsdom
import { act, fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../../ipc/api");
vi.mock("../../app/nativeMenu", () => ({ popup: vi.fn(async () => {}) }));
vi.mock("../../app/searchActions", () => ({
  openSmartFolder: vi.fn(async () => {}),
  clearSearch: vi.fn(async () => {}),
  enterSession: vi.fn(async () => {}),
}));
vi.mock("../../app/openFolder", () => ({ openFolder: vi.fn(async () => null) }));

import { openSmartFolder } from "../../app/searchActions";
import { tagsList } from "../../ipc/api";
import { popup } from "../../app/nativeMenu";
import { setLanguage, t } from "../../i18n";
import type { SearchQuery } from "../../ipc/types";
import { useCatalog } from "../../stores/catalog";
import { useLibrary } from "../../stores/library";
import { useListView } from "../../stores/listView";
import { useSearch } from "../../stores/search";
import { useSmart } from "../../stores/smart";
import { useTagManager } from "../../stores/tagManager";
import { useToast } from "../../stores/toast";
import Sidebar from "./Sidebar";

const Q: SearchQuery = { text: "猫", scope: { kind: "all" } };
const folderRoot = { generation: 1, kind: "folder" as const, path: "/p", name: "p", recursive: false, focus: null };
const names = (c: HTMLElement) => [...c.querySelectorAll(".sidebar-title")].map((e) => e.textContent);

beforeEach(() => {
  setLanguage("zh-CN");
  vi.clearAllMocks();
  useSearch.getState().reset();
  useCatalog.setState({ root: folderRoot });
  useLibrary.setState({ libraries: [], rootLibs: [{ id: 1, rel: "" }], tags: [] });
  useListView.setState({ treeVisible: true, sidebarCollapsed: { libraries: false, smart: false, tags: false, tree: false } });
  useSmart.setState({
    items: [{ id: 4, name: "封面候选", query: Q }, { id: 5, name: "待整理", query: Q }],
    counts: new Map([[4, 12]]),
  });
});

describe("侧栏的智能文件夹与标签两段", () => {
  it("根不在素材库里且不是搜索会话：两段都不渲染", () => {
    useLibrary.setState({ rootLibs: [] });
    const { container } = render(<Sidebar nodes={[]} total={0} />);
    expect(names(container)).not.toContain(t("sidebar.smart"));
    expect(names(container)).not.toContain(t("sidebar.tags"));
  });

  it("根在素材库里：顺序是素材库、智能文件夹、标签、目录树；搜索会话里也出现", () => {
    const { container, rerender } = render(<Sidebar nodes={[]} total={0} />);
    expect(names(container)).toEqual([t("sidebar.libraries"), t("sidebar.smart"), t("sidebar.tags"), t("tree.title")]);
    act(() => {
      useLibrary.setState({ rootLibs: [] });
      useCatalog.setState({ root: { ...folderRoot, kind: "search", path: "" } });
    });
    rerender(<Sidebar nodes={[]} total={0} />);
    expect(names(container)).toContain(t("sidebar.smart"));
  });

  it("点智能文件夹调 openSmartFolder 并带上它自己；行上显示计数，没算出来的不显示", () => {
    render(<Sidebar nodes={[]} total={0} />);
    const row = screen.getByRole("button", { name: /封面候选/ });
    expect(row.textContent).toContain("12");
    expect(screen.getByRole("button", { name: /待整理/ }).querySelector(".dir-count")).toBeNull();
    fireEvent.click(row);
    expect(openSmartFolder).toHaveBeenCalledWith(expect.objectContaining({ id: 4, name: "封面候选" }));
  });

  it("所在素材库已不在清单里（missing）：置灰并有说明，点了不打开、只提示", () => {
    act(() => useSmart.setState({ items: [{ id: 6, name: "旧库", query: { text: "", scope: { kind: "lib", id: 0 } }, missing: true }] }));
    render(<Sidebar nodes={[]} total={0} />);
    const row = screen.getByRole("button", { name: /旧库/ });
    expect(row.className).toContain("smart-item-missing");
    expect(row.title).toBe(t("smart.missing"));
    fireEvent.click(row);
    expect(openSmartFolder).not.toHaveBeenCalled();
    expect(useToast.getState().current?.text).toBe(t("smart.missing"));
  });

  it("计数随 smartCounts 事件变化", () => {
    render(<Sidebar nodes={[]} total={0} />);
    act(() => useSmart.getState().apply({ type: "smartCounts", items: [{ id: 4, count: 30 }] }));
    expect(screen.getByRole("button", { name: /封面候选/ }).textContent).toContain("30");
  });

  it("正在编辑的那个高亮", () => {
    render(<Sidebar nodes={[]} total={0} />);
    act(() => useSearch.getState().setEditingSmart(5));
    expect(screen.getByRole("button", { name: /待整理/ }).className).toContain("dir-item-active");
    expect(screen.getByRole("button", { name: /封面候选/ }).className).not.toContain("dir-item-active");
  });

  it("右键弹原生菜单：改名、编辑条件、删除", () => {
    render(<Sidebar nodes={[]} total={0} />);
    fireEvent.contextMenu(screen.getByRole("button", { name: /封面候选/ }));
    const nodes = vi.mocked(popup).mock.calls[0][0] as { label?: string }[];
    expect(nodes.map((n) => n.label)).toEqual([t("smart.rename"), t("smart.editCond"), t("smart.delete")]);
  });

  it("没有智能文件夹：不出现这一段", () => {
    useSmart.setState({ items: [], counts: new Map() });
    const { container } = render(<Sidebar nodes={[]} total={0} />);
    expect(names(container)).not.toContain(t("sidebar.smart"));
  });

  it("标签段只显示计数最多的 8 个，末行“全部标签…”打开标签管理", async () => {
    vi.mocked(tagsList).mockResolvedValue(Array.from({ length: 11 }, (_, i) => ({ name: `标${i}`, count: i + 1, depth: 0 })));
    render(<Sidebar nodes={[]} total={0} />);
    await act(async () => { await Promise.resolve(); await Promise.resolve(); });
    const rows = document.querySelectorAll(".tag-row");
    expect(rows.length).toBe(8);
    expect(rows[0].textContent).toContain("标10");
    expect(document.body.textContent).not.toContain("标2" + "1");
    fireEvent.click(screen.getByRole("button", { name: t("sidebar.allTags") }));
    expect(useTagManager.getState().open).toBe(true);
  });

  it("点标签：查询里加上该标签，范围按默认（素材库里是全部素材库）", async () => {
    vi.mocked(tagsList).mockResolvedValue([{ name: "角色", count: 3, depth: 0 }]);
    render(<Sidebar nodes={[]} total={0} />);
    await act(async () => { await Promise.resolve(); await Promise.resolve(); });
    fireEvent.click(screen.getByRole("button", { name: /角色/ }));
    const q = useSearch.getState().query;
    expect(q.tags).toEqual({ names: ["角色"], mode: "all" });
    expect(q.scope).toEqual({ kind: "all" });
  });

  it("两段可折叠", () => {
    const { container } = render(<Sidebar nodes={[]} total={0} />);
    fireEvent.click(screen.getByRole("button", { name: t("sidebar.smart") }));
    expect(useListView.getState().sidebarCollapsed.smart).toBe(true);
    expect(container.querySelector(".smart-list")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: t("sidebar.tags") }));
    expect(useListView.getState().sidebarCollapsed.tags).toBe(true);
  });
});

describe("标签段按当前范围取", () => {
  const flush = () => act(async () => { await Promise.resolve(); await Promise.resolve(); });

  it("根只在一个库里：取该库的标签（不碰全局缓存），tags 事件后重取", async () => {
    useLibrary.setState({ rootLibs: [{ id: 3, rel: "" }], tags: [{ name: "全局", count: 99, depth: 0 }] });
    vi.mocked(tagsList).mockResolvedValue([{ name: "本库", count: 2, depth: 0 }]);
    render(<Sidebar nodes={[]} total={0} />);
    await flush();
    expect(tagsList).toHaveBeenCalledWith(3);
    expect(screen.getByRole("button", { name: /本库/ })).toBeTruthy();
    expect(screen.queryByRole("button", { name: /全局/ })).toBeNull();
    expect(useLibrary.getState().tags).toEqual([{ name: "全局", count: 99, depth: 0 }]);
    vi.mocked(tagsList).mockResolvedValue([{ name: "新的", count: 5, depth: 0 }]);
    act(() => useLibrary.getState().apply({ type: "tags" }));
    await flush();
    expect(screen.getByRole("button", { name: /新的/ })).toBeTruthy();
  });

  it("搜索会话或多个库：用全局列表", async () => {
    useLibrary.setState({ rootLibs: [{ id: 3, rel: "" }, { id: 4, rel: "x" }], tags: [{ name: "全局", count: 9, depth: 0 }] });
    render(<Sidebar nodes={[]} total={0} />);
    await flush();
    expect(tagsList).not.toHaveBeenCalledWith(3);
    expect(screen.getByRole("button", { name: /全局/ })).toBeTruthy();
  });
});
