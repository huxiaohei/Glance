// @vitest-environment jsdom
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { registerCommands } from "../../app/commands";
import { handleKeyDown } from "../../app/useKeyboard";
import { IS_MAC } from "../../app/keys";
import { searchFacets, tagsList } from "../../ipc/api";
import { setLanguage, t } from "../../i18n";
import type { SearchQuery } from "../../ipc/types";
import { emptyQuery } from "../../lib/searchQuery";
import { useCatalog } from "../../stores/catalog";
import { useFilterUi } from "../../stores/filterUi";
import { useLibrary } from "../../stores/library";
import { useSearch } from "../../stores/search";
import FilterBar from "./FilterBar";

vi.mock("../../ipc/api");

const flush = () => act(async () => void (await new Promise((r) => setTimeout(r, 0))));
const query = () => useSearch.getState().query;
const setQ = (over: Partial<SearchQuery>) => act(() => useSearch.getState().setQuery({ ...emptyQuery({ kind: "all" }), ...over }));
const addChip = (key: string) => fireEvent.click(screen.getByRole("button", { name: t("filter.add", { name: t(`filter.name.${key}` as never) }) }));
const dialog = () => screen.getByRole("dialog");
const check = (name: string | RegExp) => fireEvent.click(within(dialog()).getByRole("checkbox", { name }));
const click = (name: string | RegExp, role = "button") => fireEvent.click(within(dialog()).getByRole(role, { name }));
const field = (label: string) => within(dialog()).getByLabelText(label) as HTMLInputElement;

let off: () => void;
beforeEach(() => {
  setLanguage("zh-CN");
  vi.mocked(tagsList).mockResolvedValue([]);
  vi.mocked(searchFacets).mockReset().mockResolvedValue({
    formats: [{ key: "png", count: 5 }, { key: "jpeg", count: 2 }],
    cameras: [{ name: "X100", count: 3 }],
    domains: [{ name: "example.com", count: 4 }],
  });
  useSearch.getState().reset();
  useFilterUi.getState().close();
  useCatalog.setState({ root: { generation: 3, kind: "folder", path: "/p", name: "p", recursive: false, focus: null } });
  useLibrary.setState({
    rootLibs: [{ id: 1, rel: "" }],
    tags: [
      { name: "角色", count: 3, depth: 0 },
      { name: "角色/女", count: 2, depth: 1 },
      { name: "场景", count: 1, depth: 0 },
    ],
  });
});
afterEach(() => off?.());

describe("FilterBar 显示与胶囊", () => {
  it("没有条件、没按 Mod+F 时不渲染", () => {
    const { container } = render(<FilterBar />);
    expect(container.firstChild).toBeNull();
  });

  it("按过 Mod+F（barOpen）出现；未生效的是虚线“＋ X”，颜色也在其中", () => {
    act(() => useSearch.getState().openBar());
    render(<FilterBar />);
    for (const k of ["tags", "color", "formats", "size", "orient", "rating", "time", "more"])
      expect(screen.getByRole("button", { name: t("filter.add", { name: t(`filter.name.${k}` as never) }) })).toBeTruthy();
  });

  it("加一个方向条件后出现胶囊“方向：竖图”，点 ✕ 后消失", () => {
    render(<FilterBar />);
    setQ({ orient: { shape: "portrait" } });
    expect(screen.getByText("方向：竖图")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("filter.remove") }));
    expect(query().orient).toBeUndefined();
    expect(screen.queryByText("方向：竖图")).toBeNull();
  });

  it("根不涉及素材库时标签、星级不出现，更多里没有“有来源”与来源网站", async () => {
    useLibrary.setState({ rootLibs: [] });
    act(() => useSearch.getState().openBar());
    render(<FilterBar />);
    expect(screen.queryByRole("button", { name: t("filter.add", { name: t("filter.name.rating") }) })).toBeNull();
    expect(screen.queryByRole("button", { name: t("filter.add", { name: t("filter.name.tags") }) })).toBeNull();
    addChip("more");
    await flush();
    expect(within(dialog()).queryByRole("checkbox", { name: t("search.chip.source") })).toBeNull();
    expect(within(dialog()).queryByRole("checkbox", { name: "example.com" })).toBeNull();
    expect(within(dialog()).getByRole("checkbox", { name: t("search.chip.alpha") })).toBeTruthy();
  });

  it("搜索会话里（根是搜索根）总算涉及素材库", () => {
    useLibrary.setState({ rootLibs: [] });
    useCatalog.setState({ root: { generation: 3, kind: "search", path: "", name: "s", recursive: true, focus: null } });
    act(() => useSearch.getState().openBar());
    render(<FilterBar />);
    expect(screen.getByRole("button", { name: t("filter.add", { name: t("filter.name.rating") }) })).toBeTruthy();
  });

  it("点已生效胶囊打开对应弹层；再点一次收起", () => {
    render(<FilterBar />);
    setQ({ rating: { min: 3 } });
    fireEvent.click(screen.getByText("星级：≥ 3"));
    expect(dialog()).toBeTruthy();
    fireEvent.click(screen.getByText("星级：≥ 3"));
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("“清除”清空条件与文字；“保存为智能文件夹”调回调，编辑时多“更新”", () => {
    const onSaveSmart = vi.fn();
    const onUpdateSmart = vi.fn();
    render(<FilterBar onSaveSmart={onSaveSmart} onUpdateSmart={onUpdateSmart} />);
    setQ({ text: "猫", rating: { min: 1 } });
    expect(screen.queryByRole("button", { name: t("filter.update") })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: t("filter.saveSmart") }));
    expect(onSaveSmart).toHaveBeenCalledOnce();
    act(() => useSearch.getState().setEditingSmart(4));
    fireEvent.click(screen.getByRole("button", { name: t("filter.update") }));
    expect(onUpdateSmart).toHaveBeenCalledOnce();
    fireEvent.click(screen.getByRole("button", { name: t("filter.clear") }));
    expect(query().rating).toBeUndefined();
    expect(query().text).toBe("");
  });
});

describe("弹层行为", () => {
  it("点外面关闭；Esc 只关弹层", () => {
    act(() => useSearch.getState().openBar());
    render(<FilterBar />);
    addChip("orient");
    expect(dialog()).toBeTruthy();
    fireEvent.pointerDown(document.body);
    expect(screen.queryByRole("dialog")).toBeNull();
    addChip("orient");
    fireEvent.keyDown(dialog(), { key: "Escape" });
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(useSearch.getState().barOpen).toBe(true);
  });

  it("弹层开着时按 Mod+A 不执行命令、Esc 只关弹层（焦点在弹层外）", () => {
    const run = vi.fn();
    off = registerCommands([{ id: "test.all", title: "cmd.select.all", category: "cmd.cat.general", keys: ["Mod+A"], views: "all", run }]);
    act(() => useSearch.getState().openBar());
    render(<FilterBar />);
    addChip("orient");
    const mod = IS_MAC ? { metaKey: true } : { ctrlKey: true };
    const e = new KeyboardEvent("keydown", { key: "a", cancelable: true, ...mod });
    handleKeyDown(e);
    expect(run).not.toHaveBeenCalled();
    expect(e.defaultPrevented).toBe(true);
    act(() => handleKeyDown(new KeyboardEvent("keydown", { key: "Escape", cancelable: true })));
    expect(screen.queryByRole("dialog")).toBeNull();
    // 关了之后命令恢复
    handleKeyDown(new KeyboardEvent("keydown", { key: "a", cancelable: true, ...mod }));
    expect(run).toHaveBeenCalledOnce();
  });

  it("弹层在窗口内：位置夹在 8 px 边距里", () => {
    act(() => useSearch.getState().openBar());
    render(<FilterBar />);
    addChip("orient");
    const s = dialog().style;
    expect(parseFloat(s.left)).toBeGreaterThanOrEqual(8);
    expect(parseFloat(s.top)).toBeGreaterThanOrEqual(8);
  });
});

describe("基础弹层改动 → query", () => {
  beforeEach(() => {
    act(() => useSearch.getState().openBar());
  });

  it("标签：勾选、匹配任一、没有标签；全取消后条件消失", async () => {
    render(<FilterBar />);
    addChip("tags");
    await flush();
    check("角色");
    check("场景");
    expect(query().tags).toEqual({ names: ["角色", "场景"], mode: "all" });
    click(t("filter.match.any"), "radio");
    expect(query().tags).toEqual({ names: ["角色", "场景"], mode: "any" });
    check("场景");
    check("角色");
    expect(query().tags).toBeUndefined();
    // 名单空时选“任一”不留空条件，再勾选沿用所选的模式
    check("场景");
    expect(query().tags).toEqual({ names: ["场景"], mode: "any" });
    check(t("filter.tags.none"));
    expect(query().tags).toEqual({ none: true });
    check(t("filter.tags.none"));
    expect(query().tags).toBeUndefined();
  });

  it("标签：输入框过滤候选", async () => {
    render(<FilterBar />);
    addChip("tags");
    await flush();
    fireEvent.change(within(dialog()).getByPlaceholderText(t("filter.tags.search")), { target: { value: "场" } });
    expect(within(dialog()).queryByRole("checkbox", { name: "角色" })).toBeNull();
    expect(within(dialog()).getByRole("checkbox", { name: "场景" })).toBeTruthy();
  });

  it("格式：选项与计数来自 searchFacets（用不含本项条件的查询、当前会话代号）", async () => {
    render(<FilterBar />);
    addChip("formats");
    await flush();
    expect(vi.mocked(searchFacets)).toHaveBeenCalledWith(expect.objectContaining({ text: "" }), 3);
    expect(within(dialog()).getByRole("checkbox", { name: "PNG" }).textContent).toContain("5");
    check("PNG");
    check("JPEG");
    expect(query().formats).toEqual(["png", "jpeg"]);
    check("PNG");
    expect(query().formats).toEqual(["jpeg"]);
    check("JPEG");
    expect(query().formats).toBeUndefined();
  });

  it("尺寸：三个预设", () => {
    render(<FilterBar />);
    addChip("size");
    click(t("filter.size.p1080"));
    expect(query().size).toEqual({ short: [1080, null] });
    click(t("filter.size.p4k"));
    expect(query().size).toEqual({ long: [3840, null] });
    click(t("filter.size.small"));
    expect(query().size).toEqual({ long: [null, 511] });
  });

  it("尺寸：输入框在失焦或回车时才提交，不逐字触发查询", () => {
    render(<FilterBar />);
    addChip("size");
    let writes = 0;
    useSearch.subscribe((s, p) => { if (s.query !== p.query) writes++; });
    const el = field(t("filter.size.shortMin"));
    fireEvent.change(el, { target: { value: "8" } });
    fireEvent.change(el, { target: { value: "80" } });
    fireEvent.change(el, { target: { value: "800" } });
    expect(writes).toBe(0);
    fireEvent.blur(el);
    expect(query().size).toEqual({ short: [800, null] });
    expect(writes).toBe(1);
    const mx = field(t("filter.size.longMax"));
    fireEvent.change(mx, { target: { value: "2000" } });
    fireEvent.keyDown(mx, { key: "Enter" });
    expect(query().size).toEqual({ short: [800, null], long: [null, 2000] });
    fireEvent.change(el, { target: { value: "" } });
    fireEvent.blur(el);
    expect(query().size).toEqual({ long: [null, 2000] });
  });

  it("方向：横 / 竖 / 方与比例", () => {
    render(<FilterBar />);
    addChip("orient");
    click(t("search.shape.landscape"), "radio");
    expect(query().orient).toEqual({ shape: "landscape" });
    click(t("search.shape.square"), "radio");
    expect(query().orient).toEqual({ shape: "square" });
    click("16:9");
    expect(query().orient).toEqual({ ratio: "16:9" });
    click("16:9");
    expect(query().orient).toBeUndefined();
  });

  it("星级：至少 N 星、没有星级", () => {
    render(<FilterBar />);
    addChip("rating");
    click(t("filter.rating.atLeast", { n: 4 }));
    expect(query().rating).toEqual({ min: 4 });
    check(t("filter.rating.none"));
    expect(query().rating).toEqual({ none: true });
    check(t("filter.rating.none"));
    expect(query().rating).toBeUndefined();
  });

  it("时间：预设、切换字段保留预设、日期输入失焦提交", () => {
    render(<FilterBar />);
    addChip("time");
    click(t("search.timePreset.7d"));
    expect(query().time).toEqual({ field: "collected", preset: "7d" });
    click(t("search.timeField.shot"), "radio");
    expect(query().time).toEqual({ field: "shot", preset: "7d" });
    const from = field(t("filter.time.from"));
    fireEvent.change(from, { target: { value: "2024-01-02" } });
    expect(query().time).toEqual({ field: "shot", preset: "7d" });
    fireEvent.blur(from);
    expect(query().time).toEqual({ field: "shot", from: "2024-01-02", to: null });
    fireEvent.change(from, { target: { value: "" } });
    fireEvent.blur(from);
    expect(query().time).toBeUndefined();
  });

  it("更多：开关、文件大小（MB）、相机与来源网站", async () => {
    render(<FilterBar />);
    addChip("more");
    await flush();
    check(t("search.chip.alpha"));
    check(t("search.chip.gps"));
    check(t("search.chip.source"));
    expect(query().more).toEqual({ alpha: true, gps: true, source: true });
    check(t("search.chip.gps"));
    expect(query().more).toEqual({ alpha: true, source: true });
    const min = field(t("filter.more.bytesMin"));
    fireEvent.change(min, { target: { value: "1.5" } });
    fireEvent.blur(min);
    expect(query().more?.bytes).toEqual([1572864, null]);
    const max = field(t("filter.more.bytesMax"));
    fireEvent.change(max, { target: { value: "10" } });
    fireEvent.blur(max);
    expect(query().more?.bytes).toEqual([1572864, 10485760]);
    check("X100");
    check("example.com");
    expect(query().more?.cameras).toEqual(["X100"]);
    expect(query().more?.domains).toEqual(["example.com"]);
    check("X100");
    expect(query().more?.cameras).toBeUndefined();
  });

  it("关闭弹层时输入框里没提交的值先提交（不丢）", () => {
    render(<FilterBar />);
    addChip("size");
    fireEvent.change(field(t("filter.size.shortMin")), { target: { value: "300" } });
    fireEvent.pointerDown(document.body);
    expect(query().size).toEqual({ short: [300, null] });
  });
});
