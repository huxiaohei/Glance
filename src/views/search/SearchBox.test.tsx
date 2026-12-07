// @vitest-environment jsdom
import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { searchProbeClipboard, tagsList } from "../../ipc/api";
import { popup } from "../../app/nativeMenu";
import type { MenuNode } from "../../app/contextMenu";
import { t } from "../../i18n";
import { useCatalog } from "../../stores/catalog";
import { useLibrary } from "../../stores/library";
import { useSearch } from "../../stores/search";
import SearchBox, { SEARCH_DEBOUNCE_MS } from "./SearchBox";

vi.mock("../../ipc/api");
vi.mock("../../app/nativeMenu", () => ({ popup: vi.fn() }));

const input = () => screen.getByRole("searchbox") as HTMLInputElement;
const type = (v: string) => fireEvent.change(input(), { target: { value: v } });
const lib = (id: number, name: string) => ({ id, name, path: `/${name}`, count: 1, state: "ready" as const, isDefault: id === 1, thumbs: [] });

beforeEach(() => {
  vi.useFakeTimers();
  vi.mocked(tagsList).mockResolvedValue([]);
  vi.mocked(popup).mockReset().mockResolvedValue(undefined);
  useSearch.getState().reset();
  useLibrary.setState({ libraries: [], rootLibs: [], tags: [{ name: "角色", count: 3, depth: 0 }, { name: "场景", count: 2, depth: 0 }] });
  useCatalog.setState({ root: { generation: 1, kind: "folder", path: "/p", name: "p", recursive: false, focus: null } });
});
afterEach(() => vi.useRealTimers());

describe("SearchBox 输入", () => {
  it("输入后 150 ms 才写进查询，只写一次", () => {
    expect(SEARCH_DEBOUNCE_MS).toBe(150);
    render(<SearchBox />);
    let writes = 0;
    useSearch.subscribe((s, p) => { if (s.query !== p.query) writes++; });
    type("c");
    type("ca");
    type("cat");
    act(() => { vi.advanceTimersByTime(149); });
    expect(useSearch.getState().query.text).toBe("");
    act(() => { vi.advanceTimersByTime(1); });
    expect(useSearch.getState().query.text).toBe("cat");
    expect(writes).toBe(1);
    expect(useSearch.getState().barOpen).toBe(true);
  });

  it("输入法组字中不写，组字结束后再防抖写入", () => {
    render(<SearchBox />);
    fireEvent.compositionStart(input());
    type("ni");
    act(() => { vi.advanceTimersByTime(500); });
    expect(useSearch.getState().query.text).toBe("");
    fireEvent.compositionEnd(input(), { data: "你" });
    act(() => { vi.advanceTimersByTime(150); });
    expect(useSearch.getState().query.text).toBe("ni");
  });

  it("外部清空查询时输入框跟着清空", () => {
    render(<SearchBox />);
    type("cat");
    act(() => { vi.advanceTimersByTime(150); });
    act(() => useSearch.getState().clear());
    expect(input().value).toBe("");
  });
});

describe("SearchBox 的 # 标签提示", () => {
  it("#角 出现提示，选中后文字去掉 #角、条件里有标签", () => {
    render(<SearchBox />);
    type("cat #角");
    const opt = screen.getByRole("option", { name: "角色" });
    fireEvent.click(opt);
    expect(input().value).toBe("cat");
    const q = useSearch.getState().query;
    expect(q.text).toBe("cat");
    expect(q.tags).toEqual({ names: ["角色"], mode: "all" });
    expect(screen.queryByRole("listbox")).toBeNull();
  });

  it("提示打开时不把 #片段 当文字去查", () => {
    render(<SearchBox />);
    type("cat #角");
    act(() => { vi.advanceTimersByTime(150); });
    expect(useSearch.getState().query.text).toBe("cat");
  });

  it("方向键加回车选中；已在条件里的标签不再提示", () => {
    render(<SearchBox />);
    type("#");
    fireEvent.keyDown(input(), { key: "ArrowDown" });
    fireEvent.keyDown(input(), { key: "Enter" });
    expect(useSearch.getState().query.tags).toEqual({ names: ["角色"], mode: "all" });
    type("#");
    expect(screen.queryByRole("option", { name: "角色" })).toBeNull();
    expect(screen.getByRole("option", { name: "场景" })).toBeTruthy();
  });

  it("提示打开时第一次 Esc 只关提示", () => {
    render(<SearchBox />);
    type("#角");
    fireEvent.keyDown(input(), { key: "Escape" });
    expect(screen.queryByRole("listbox")).toBeNull();
    expect(input().value).toBe("#角");
  });
});

describe("SearchBox 的输入法保护（keyCode 229）", () => {
  it("提示开着时 Enter（keyCode 229）不选提示", () => {
    render(<SearchBox />);
    type("#角");
    fireEvent.keyDown(input(), { key: "Enter", keyCode: 229 });
    expect(useSearch.getState().query.tags).toBeUndefined();
    expect(input().value).toBe("#角");
  });

  it("Esc（keyCode 229）不清空搜索", async () => {
    render(<SearchBox />);
    type("cat");
    act(() => { vi.advanceTimersByTime(150); });
    await act(async () => { fireEvent.keyDown(input(), { key: "Escape", keyCode: 229 }); });
    expect(useSearch.getState().query.text).toBe("cat");
    expect(input().value).toBe("cat");
  });
});

describe("SearchBox 的 Esc", () => {
  it("已空时 Esc：收起筛选条并失焦", () => {
    render(<SearchBox />);
    input().focus();
    act(() => useSearch.getState().openBar());
    fireEvent.keyDown(input(), { key: "Escape" });
    expect(useSearch.getState().barOpen).toBe(false);
    expect(document.activeElement).not.toBe(input());
  });

  it("有文字：第一次清空并仍聚焦，已空：第二次失焦", async () => {
    render(<SearchBox />);
    input().focus();
    type("cat");
    act(() => { vi.advanceTimersByTime(150); });
    await act(async () => { fireEvent.keyDown(input(), { key: "Escape" }); });
    expect(input().value).toBe("");
    expect(useSearch.getState().active).toBe(false);
    expect(document.activeElement).toBe(input());
    await act(async () => { fireEvent.keyDown(input(), { key: "Escape" }); });
    expect(document.activeElement).not.toBe(input());
  });

  it("只有条件没有文字也算有内容：清空搜索", async () => {
    render(<SearchBox />);
    input().focus();
    act(() => useSearch.getState().setQuery({ text: "", scope: { kind: "folder" }, tags: { names: ["a"], mode: "all" } }));
    await act(async () => { fireEvent.keyDown(input(), { key: "Escape" }); });
    expect(useSearch.getState().active).toBe(false);
    expect(document.activeElement).toBe(input());
  });

  it("组字中的 Esc 不处理", async () => {
    render(<SearchBox />);
    input().focus();
    type("cat");
    act(() => { vi.advanceTimersByTime(150); });
    await act(async () => { fireEvent.keyDown(input(), { key: "Escape", isComposing: true }); });
    expect(useSearch.getState().query.text).toBe("cat");
  });
});

describe("SearchBox 的范围", () => {
  it("没有素材库时只有“当前文件夹”一项", () => {
    render(<SearchBox />);
    const sel = screen.getByRole("combobox", { name: t("search.scope") }) as HTMLSelectElement;
    expect([...sel.options].map((o) => o.text)).toEqual([t("search.scope.folder")]);
  });

  it("有素材库时多“全部素材库”与各库名；选库写进查询范围", () => {
    useLibrary.setState({ libraries: [lib(1, "参考"), lib(2, "UI")] });
    render(<SearchBox />);
    const sel = screen.getByRole("combobox", { name: t("search.scope") }) as HTMLSelectElement;
    expect([...sel.options].map((o) => o.text)).toEqual([t("search.scope.folder"), t("search.scope.all"), "参考", "UI"]);
    fireEvent.change(sel, { target: { value: "lib:2" } });
    expect(useSearch.getState().query.scope).toEqual({ kind: "lib", id: 2 });
    fireEvent.change(sel, { target: { value: "all" } });
    expect(useSearch.getState().query.scope).toEqual({ kind: "all" });
  });

  it("没在搜索时范围跟随默认：根在素材库里是全部素材库", () => {
    useLibrary.setState({ libraries: [lib(1, "参考")], rootLibs: [{ id: 1, rel: "" }] });
    render(<SearchBox />);
    expect(useSearch.getState().query.scope).toEqual({ kind: "all" });
  });
});

describe("SearchBox 的“…”菜单", () => {
  it("用剪贴板里的图查找相似：加相似条件，范围改为全部素材库", async () => {
    useLibrary.setState({ libraries: [lib(1, "参考")] });
    vi.mocked(searchProbeClipboard).mockResolvedValue({ probe: 7, label: "", kind: "clipboard" });
    render(<SearchBox />);
    fireEvent.click(screen.getByRole("button", { name: t("search.more") }));
    const nodes = vi.mocked(popup).mock.calls[0][0] as MenuNode[];
    const item = nodes[0] as Extract<MenuNode, { kind: "item" }>;
    expect(item.label).toBe(t("search.similarClipboard"));
    await act(async () => { item.run(); });
    const q = useSearch.getState().query;
    expect(q.similar).toEqual({ probe: 7, label: "" });
    expect(q.scope).toEqual({ kind: "all" });
  });

  it("没有素材库：范围保持当前文件夹", async () => {
    useLibrary.setState({ libraries: [] });
    vi.mocked(searchProbeClipboard).mockResolvedValue({ probe: 7, label: "", kind: "clipboard" });
    render(<SearchBox />);
    fireEvent.click(screen.getByRole("button", { name: t("search.more") }));
    const item = (vi.mocked(popup).mock.calls[0][0] as MenuNode[])[0] as Extract<MenuNode, { kind: "item" }>;
    await act(async () => { item.run(); });
    expect(useSearch.getState().query.scope).toEqual({ kind: "folder" });
  });

  it("剪贴板里没有图：提示，不改查询", async () => {
    vi.mocked(searchProbeClipboard).mockRejectedValue("empty");
    render(<SearchBox />);
    fireEvent.click(screen.getByRole("button", { name: t("search.more") }));
    const item = (vi.mocked(popup).mock.calls[0][0] as MenuNode[])[0] as Extract<MenuNode, { kind: "item" }>;
    await act(async () => { item.run(); });
    expect(useSearch.getState().query.similar).toBeUndefined();
  });
});

describe("SearchBox 的标记", () => {
  it("外框带 data-search-box，供拖放落点判断", () => {
    const { container } = render(<SearchBox />);
    expect(container.querySelector("[data-search-box]")).not.toBeNull();
  });
});
