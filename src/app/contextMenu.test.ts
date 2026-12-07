// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("./fileOps", () => ({
  transferTo: vi.fn(),
  pickAndTransfer: vi.fn(),
  transferToNewChild: vi.fn(),
  opTargets: vi.fn(() => [1]),
  readTargets: vi.fn(() => [1]),
  trashTargets: vi.fn(),
  copyImage: vi.fn(),
  copyPaths: vi.fn(),
  revealFirst: vi.fn(),
}));
vi.mock("../ipc/api", () => ({
  fsRecentTargets: vi.fn(async () => ["/a/pics"]),
  libraryAdd: vi.fn(async () => ({ id: 1, name: "x", path: "/x", count: null, state: "ready", isDefault: true })),
}));
vi.mock("./nativeMenu", () => ({ popup: vi.fn(async () => {}) }));
// contextMenu → libraryActions 会连带载入 openFolder，它在载入时就要用到上面没模拟的接口
vi.mock("./openFolder", () => ({ openFolder: vi.fn() }));

import { setLanguage, t } from "../i18n";
import type { MessageKey } from "../i18n";
import { fsRecentTargets } from "../ipc/api";
import { useCatalog } from "../stores/catalog";
import { useNav } from "../stores/nav";
import { registerCompareCommands } from "../views/compare/compareCommands";
import { registerGridCommands } from "../views/grid/gridCommands";
import { buildBlankMenu, buildImageMenu, buildLibraryMenu, buildStartLibraryMenu, showBlankMenu, showImageMenu, type MenuNode } from "./contextMenu";
import { registerFileCommands } from "./fileCommands";
import { useEditUi } from "../stores/editUi";
import { noteAnimated } from "../stores/animated";
import { registerEditCommands } from "../views/edit/editCommands";
import { opTargets, pickAndTransfer, transferTo, transferToNewChild } from "./fileOps";
import { popup } from "./nativeMenu";
import { useSettings } from "../stores/settings";
import { useGridCtx } from "../stores/gridCtx";

let unregister: Array<() => void> = [];
beforeEach(() => {
  unregister = [registerFileCommands(true), registerGridCommands(), registerCompareCommands()];
});
afterEach(() => {
  unregister.forEach((u) => u());
  vi.clearAllMocks();
});

const T = (k: MessageKey) => t(k);
type Item = Extract<MenuNode, { kind: "item" }>;
type Sub = Extract<MenuNode, { kind: "submenu" }>;
const labels = (nodes: MenuNode[]) => nodes.map((n) => (n.kind === "separator" ? "-" : n.label));
const find = (nodes: MenuNode[], label: string) => nodes.find((n) => n.kind !== "separator" && n.label === label)!;

describe("buildImageMenu", () => {
  it("网格单选：四组齐全，顺序与表一致，快捷键取自命令表", () => {
    const m = buildImageMenu({ view: "grid", count: 1, recent: [] });
    expect(labels(m)).toEqual([
      T("cmd.grid.open"), T("cmd.grid.edit"), "-", t("menu.newDirWith", { n: 1 }), T("cmd.file.rename"), T("menu.moveTo"), T("menu.copyTo"), T("cmd.file.trash"), "-", T("cmd.file.copyImage"), T("cmd.file.copyPath"), T("cmd.file.revealMac"),
    ]);
    expect((find(m, T("cmd.grid.open")) as Item).accelerator).toBe("Enter");
    expect((find(m, T("cmd.grid.edit")) as Item).accelerator).toBe("E");
    expect((find(m, T("cmd.file.rename")) as Item).accelerator).toBe("F2");
    expect((find(m, T("cmd.file.trash")) as Item).accelerator).toBe("Mod+Backspace");
    expect((find(m, T("cmd.file.copyImage")) as Item).accelerator).toBe("Mod+C");
    expect((find(m, T("cmd.file.copyPath")) as Item).accelerator).toBe("Mod+Shift+C");
    expect((find(m, T("cmd.file.revealMac")) as Item).accelerator).toBeUndefined();
    expect(m.every((n) => n.kind === "separator" || n.enabled)).toBe(true);
  });

  it("多选时打开、重命名、复制图片、显示均不可用，其余可用", () => {
    const m = buildImageMenu({ view: "grid", count: 3, recent: [] });
    const enabled = (l: string) => (find(m, l) as Item).enabled;
    for (const l of [T("cmd.grid.open"), T("cmd.file.rename"), T("cmd.file.copyImage"), T("cmd.file.revealMac")]) expect(enabled(l)).toBe(false);
    for (const l of [T("menu.moveTo"), T("menu.copyTo"), T("cmd.file.trash"), T("cmd.file.copyPath")]) expect(enabled(l)).toBe(true);
  });

  it("对比视图：恰为四项——移出对比、复制图片、复制路径、在访达中显示，不含删除", () => {
    const m = buildImageMenu({ view: "compare", count: 1, recent: ["/a/pics"] });
    expect(labels(m)).toEqual([T("cmd.compare.remove"), "-", T("cmd.file.copyImage"), T("cmd.file.copyPath"), T("cmd.file.revealMac")]);
    expect(m.filter((n) => n.kind !== "separator")).toHaveLength(4);
    expect((find(m, T("cmd.compare.remove")) as Item).accelerator).toBe("Delete");
  });

  it("对比视图焦点格缺失：仍是四项，只有移出对比可用", () => {
    const m = buildImageMenu({ view: "compare", count: 0, recent: [], removable: true });
    expect(labels(m)).toEqual([T("cmd.compare.remove"), "-", T("cmd.file.copyImage"), T("cmd.file.copyPath"), T("cmd.file.revealMac")]);
    const enabled = (l: string) => (find(m, l) as Item).enabled;
    expect(enabled(T("cmd.compare.remove"))).toBe(true);
    for (const l of [T("cmd.file.copyImage"), T("cmd.file.copyPath"), T("cmd.file.revealMac")]) expect(enabled(l)).toBe(false);
    expect(buildImageMenu({ view: "compare", count: 0, recent: [] })).toEqual([]);
  });

  it("没有操作对象时菜单为空", () => {
    expect(buildImageMenu({ view: "grid", count: 0, recent: [] })).toEqual([]);
  });

  it("单张视图里没有“打开”", () => {
    const m = buildImageMenu({ view: "single", count: 1, recent: [] });
    expect(labels(m)).toEqual([t("menu.newDirWith", { n: 1 }), T("cmd.file.rename"), T("menu.moveTo"), T("menu.copyTo"), T("cmd.file.trash"), "-", T("cmd.file.copyImage"), T("cmd.file.copyPath"), T("cmd.file.revealMac")]);
  });

  it("图片菜单第一层有“用选中的 2 张新建文件夹…”，移动到子菜单里不再有新建子目录", () => {
    const m = buildImageMenu({ view: "grid", count: 2, recent: [] });
    const item = find(m, t("menu.newDirWith", { n: 2 })) as Item;
    expect(item.enabled).toBe(true);
    item.run();
    expect(transferToNewChild).toHaveBeenCalledWith("move");
    const sub = find(m, T("menu.moveTo")) as Sub;
    expect(labels(sub.children)).toEqual([T("menu.pickDir")]);
  });

  it("搜索会话里图片菜单没有“用选中的 N 张新建文件夹…”", () => {
    useCatalog.setState({ root: { generation: 9, kind: "search", path: "", name: "搜索", recursive: true, focus: null } });
    const m = buildImageMenu({ view: "grid", count: 2, recent: [] });
    expect(find(m, t("menu.newDirWith", { n: 2 }))).toBeUndefined();
    expect(find(m, T("menu.moveTo"))).toBeDefined();
    useCatalog.setState({ root: null });
  });

  it("移动到的子菜单：最近目标在前，随后是选择目录；没有最近目标时不出现多余的分隔线", () => {
    const withRecent = find(buildImageMenu({ view: "grid", count: 1, recent: ["/a/pics", "/b/misc"] }), T("menu.moveTo")) as Sub;
    expect(labels(withRecent.children)).toEqual(["pics", "misc", "-", T("menu.pickDir")]);
    const none = find(buildImageMenu({ view: "grid", count: 1, recent: [] }), T("menu.moveTo")) as Sub;
    expect(labels(none.children)).toEqual([T("menu.pickDir")]);
    (find(withRecent.children, T("menu.pickDir")) as Item).run();
    expect(pickAndTransfer).toHaveBeenCalledWith("move");
  });

  it("两个最近目标的末级目录同名时显示完整路径", () => {
    const sub = find(buildImageMenu({ view: "grid", count: 1, recent: ["/a/pics", "C:\\b\\pics\\", "/c/other"] }), T("menu.moveTo")) as Sub;
    expect(labels(sub.children).slice(0, 3)).toEqual(["/a/pics", "C:\\b\\pics\\", "other"]);
  });

  it("点击最近目标以 { kind: 'path', path } 调用 transferTo", () => {
    const mv = find(buildImageMenu({ view: "grid", count: 1, recent: ["/a/pics"] }), T("menu.moveTo")) as Sub;
    (mv.children[0] as Item).run();
    expect(transferTo).toHaveBeenCalledWith("move", { kind: "path", path: "/a/pics" });
    const cp = find(buildImageMenu({ view: "grid", count: 1, recent: ["/a/pics"] }), T("menu.copyTo")) as Sub;
    (cp.children[0] as Item).run();
    expect(transferTo).toHaveBeenCalledWith("copy", { kind: "path", path: "/a/pics" });
  });

  it("复制到的子菜单没有新建子目录", () => {
    const cp = find(buildImageMenu({ view: "grid", count: 1, recent: ["/a/pics"] }), T("menu.copyTo")) as Sub;
    expect(labels(cp.children)).toEqual(["pics", "-", T("menu.pickDir")]);
  });
});

describe("showImageMenu", () => {
  beforeEach(() => {
    useCatalog.setState({ root: { path: "/r" } as never });
    useNav.getState().reset();
  });

  it("取最近目标后弹出菜单", async () => {
    await showImageMenu();
    expect(popup).toHaveBeenCalledTimes(1);
    const nodes = vi.mocked(popup).mock.calls[0][0];
    expect(labels(nodes)).toContain(T("menu.moveTo"));
    const sub = find(nodes, T("menu.moveTo")) as Sub;
    expect(labels(sub.children)[0]).toBe("pics");
  });

  it("取最近目标失败时当作没有；没有对象时不弹", async () => {
    vi.mocked(fsRecentTargets).mockRejectedValueOnce(new Error("x"));
    await showImageMenu();
    expect(popup).toHaveBeenCalledTimes(1);
    vi.mocked(opTargets).mockReturnValueOnce([]);
    await showImageMenu();
    expect(popup).toHaveBeenCalledTimes(1);
  });

  it("basket 来源的单张视图里不出重命名、移动、复制到与删除", async () => {
    useNav.getState().openCompare();
    useNav.getState().openSingle(1, "basket");
    await showImageMenu();
    const nodes = vi.mocked(popup).mock.calls[0][0];
    expect(labels(nodes)).toEqual([T("cmd.file.copyImage"), T("cmd.file.copyPath"), T("cmd.file.revealMac")]);
  });

  it("对比视图里弹出的菜单恰为四项，不含删除", async () => {
    useNav.getState().openCompare();
    await showImageMenu();
    const nodes = vi.mocked(popup).mock.calls[0][0];
    expect(labels(nodes)).toEqual([T("cmd.compare.remove"), "-", T("cmd.file.copyImage"), T("cmd.file.copyPath"), T("cmd.file.revealMac")]);
  });

  it("编辑中只出不改文件的三项：复制图片、复制路径、在访达中显示", async () => {
    const off = registerEditCommands();
    useNav.getState().openSingle(1);
    useEditUi.setState({ status: "ready", id: 1 });
    vi.mocked(opTargets).mockReturnValue([]);
    try {
      await showImageMenu();
      expect(popup).toHaveBeenCalledTimes(1);
      const nodes = vi.mocked(popup).mock.calls[0][0];
      expect(labels(nodes)).toEqual([T("cmd.file.copyImage"), T("cmd.file.copyPath"), T("cmd.file.revealMac")]);
      expect(nodes.every((n) => n.kind !== "item" || n.enabled)).toBe(true);
    } finally {
      vi.mocked(opTargets).mockImplementation(() => [1]);
      useEditUi.setState({ status: "idle", id: null });
      off();
    }
  });

  it("已知是动图时“编辑”置灰", async () => {
    const off = registerEditCommands();
    useNav.getState().openSingle(1);
    noteAnimated(1, true);
    try {
      await showImageMenu();
      const nodes = vi.mocked(popup).mock.calls[0][0];
      expect((find(nodes, T("cmd.edit.open")) as Item).enabled).toBe(false);
      useNav.getState().reset();
      await showImageMenu();
      const grid = vi.mocked(popup).mock.calls[1][0];
      expect((find(grid, T("cmd.grid.edit")) as Item).enabled).toBe(false);
      noteAnimated(1, false);
      await showImageMenu();
      const again = vi.mocked(popup).mock.calls[2][0];
      expect((find(again, T("cmd.grid.edit")) as Item).enabled).toBe(true);
    } finally {
      noteAnimated(1, false);
      off();
    }
  });

  it("对比视图里焦点格缺失时也弹出四项菜单", async () => {
    const { useBasket } = await import("../stores/basket");
    const { useCompareUi } = await import("../stores/compareUi");
    useBasket.setState({ order: [5], items: new Map(), missing: new Set([5]) });
    useCompareUi.setState({ focus: 5 });
    useNav.getState().openCompare();
    vi.mocked(opTargets).mockReturnValueOnce([]);
    await showImageMenu();
    const nodes = vi.mocked(popup).mock.calls[0][0];
    expect(labels(nodes)).toEqual([T("cmd.compare.remove"), "-", T("cmd.file.copyImage"), T("cmd.file.copyPath"), T("cmd.file.revealMac")]);
    expect((find(nodes, T("cmd.compare.remove")) as Item).enabled).toBe(true);
    expect((find(nodes, T("cmd.file.copyPath")) as Item).enabled).toBe(false);
    useBasket.setState({ order: [], items: new Map(), missing: new Set() });
    useCompareUi.setState({ focus: null });
  });

  describe("批量项", () => {
    it("网格多选：有“批量压缩… / 批量转格式…”，没有“编辑”，进行中置灰", () => {
      const m = buildImageMenu({ view: "grid", count: 2, recent: [] });
      expect((find(m, T("cmd.grid.batchCompress")) as Item).enabled).toBe(true);
      expect((find(m, T("cmd.grid.batchConvert")) as Item).enabled).toBe(true);
      expect(m.some((n) => n.kind === "item" && n.label === T("cmd.grid.edit"))).toBe(false);
      const busy = buildImageMenu({ view: "grid", count: 2, recent: [], batchBusy: true });
      expect((find(busy, T("cmd.grid.batchCompress")) as Item).enabled).toBe(false);
      expect((find(busy, T("cmd.grid.batchConvert")) as Item).enabled).toBe(false);
    });

    it("网格单选：保留“编辑”，没有批量项", () => {
      const m = buildImageMenu({ view: "grid", count: 1, recent: [] });
      expect(m.some((n) => n.kind === "item" && n.label === T("cmd.grid.batchCompress"))).toBe(false);
      expect(find(m, T("cmd.grid.edit"))).toBeTruthy();
    });

    it("HEIC / AVIF：单选时“编辑”仍可用（菜单里没有单独的压缩项，压缩页自己说明不支持）", () => {
      const m = buildImageMenu({ view: "grid", count: 1, recent: [], names: ["a.heic"] });
      expect((find(m, T("cmd.grid.edit")) as Item).enabled).toBe(true);
      expect(m.some((n) => n.kind === "item" && n.label === T("cmd.grid.batchCompress"))).toBe(false);
    });

    it("操作对象全缺系统解码组件：网格里批量两项与“编辑”都置灰", () => {
      const multi = buildImageMenu({ view: "grid", count: 2, recent: [], names: ["a.heic", "b.heic"], unavailable: true });
      expect((find(multi, T("cmd.grid.batchCompress")) as Item).enabled).toBe(false);
      expect((find(multi, T("cmd.grid.batchConvert")) as Item).enabled).toBe(false);
      const one = buildImageMenu({ view: "grid", count: 1, recent: [], names: ["a.heic"], unavailable: true });
      expect((find(one, T("cmd.grid.edit")) as Item).enabled).toBe(false);
    });

    it("多选全是 HEIC / AVIF：“批量压缩…”置灰，“批量转格式…”可用；混选仍可用", () => {
      const all = buildImageMenu({ view: "grid", count: 2, recent: [], names: ["a.heic", "b.avif"] });
      expect((find(all, T("cmd.grid.batchCompress")) as Item).enabled).toBe(false);
      expect((find(all, T("cmd.grid.batchConvert")) as Item).enabled).toBe(true);
      const mixed = buildImageMenu({ view: "grid", count: 2, recent: [], names: ["a.heic", "c.jpg"] });
      expect((find(mixed, T("cmd.grid.batchCompress")) as Item).enabled).toBe(true);
    });
  });
});

describe("buildBlankMenu / showBlankMenu", () => {
  const list = (ids: number[]) => ({ ids, groups: [{ key: "", start: 0, count: ids.length, total: ids.length }], groupBy: "dir" as const });
  beforeEach(() => {
    useGridCtx.setState({ list: list([]) });
    useCatalog.setState({ entries: new Map() });
  });
  afterEach(() => setLanguage("system"));

  it("“粘贴”（中文），网格视图下可用；设置对话框打开时置灰", () => {
    setLanguage("zh-CN");
    useCatalog.setState({ root: { path: "/r" } as never });
    useNav.getState().reset();
    const m = buildBlankMenu();
    expect(m[0].kind).toBe("item");
    expect((m[0] as Item).label).toBe("粘贴");
    expect((m[0] as Item).enabled).toBe(true);
    useSettings.setState({ open: true });
    try {
      expect((buildBlankMenu()[0] as Item).enabled).toBe(false);
    } finally {
      useSettings.setState({ open: false });
    }
  });

  it("英文界面下是 Paste", () => {
    setLanguage("en");
    expect((buildBlankMenu()[0] as Item).label).toBe("Paste");
  });

  it("网格里另有批量压缩与批量转格式，处理当前列表；列表为空时置灰", () => {
    setLanguage("zh-CN");
    expect(labels(buildBlankMenu())).toEqual(["粘贴", "-", "批量压缩…", "批量转格式…"]);
    expect((find(buildBlankMenu(), "批量压缩…") as Item).enabled).toBe(false);
    useGridCtx.setState({ list: list([1, 2]) });
    expect((find(buildBlankMenu(), "批量压缩…") as Item).enabled).toBe(true);
    expect((find(buildBlankMenu(), "批量转格式…") as Item).enabled).toBe(true);
  });

  it("列表里全是不能压缩的格式：批量压缩置灰，转格式可用", () => {
    setLanguage("zh-CN");
    useGridCtx.setState({ list: list([1, 2]) });
    useCatalog.setState({ entries: new Map([[1, { id: 1, name: "a.gif" }], [2, { id: 2, name: "b.heic" }]]) as never });
    expect((find(buildBlankMenu(), "批量压缩…") as Item).enabled).toBe(false);
    expect((find(buildBlankMenu(), "批量转格式…") as Item).enabled).toBe(true);
  });

  it("showBlankMenu 把菜单交给 popup", () => {
    setLanguage("zh-CN");
    showBlankMenu();
    expect(popup).toHaveBeenCalledTimes(1);
    expect(labels(vi.mocked(popup).mock.calls[0][0])[0]).toBe("粘贴");
  });
});

describe("查找相似图菜单项", () => {
  it("网格与单张视图单选时有“查找相似图”，带快捷键；多选置灰，对比与编辑里没有", async () => {
    const { registerSearchCommands } = await import("./searchCommands");
    const off = registerSearchCommands();
    try {
      for (const view of ["grid", "single"] as const) {
        const one = find(buildImageMenu({ view, count: 1, recent: [] }), T("cmd.search.similar")) as Item;
        expect(one.accelerator).toBe("Mod+Shift+F");
        expect(one.enabled).toBe(true);
        const many = find(buildImageMenu({ view, count: 2, recent: [] }), T("cmd.search.similar")) as Item;
        expect(many.enabled).toBe(false);
      }
      for (const view of ["compare", "edit"] as const) {
        expect(labels(buildImageMenu({ view, count: 1, recent: [], removable: true }))).not.toContain(T("cmd.search.similar"));
      }
    } finally {
      off();
    }
  });
});

describe("标注菜单项", () => {
  it("网格与单张视图有“加标签…”与“设星级 ▸ 1–5 / 清除”，带快捷键；对比与编辑里没有", async () => {
    const { registerAnnotCommands } = await import("./annotCommands");
    const off = registerAnnotCommands();
    try {
      for (const view of ["grid", "single"] as const) {
        const nodes = buildImageMenu({ view, count: 2, recent: [] });
        const tag = find(nodes, T("cmd.annot.tag")) as Item;
        expect(tag.accelerator).toBe("T");
        const sub = find(nodes, T("menu.rating")) as Sub;
        expect(labels(sub.children)).toEqual([1, 2, 3, 4, 5].map((n) => t("menu.rating.n", { n })).concat(["-", T("menu.rating.clear")]));
        expect((sub.children[0] as Item).accelerator).toBe("Mod+1");
        expect((sub.children[6] as Item).accelerator).toBe("Mod+0");
      }
      for (const view of ["compare", "edit"] as const) {
        const nodes = buildImageMenu({ view, count: 1, recent: [], removable: true });
        expect(labels(nodes)).not.toContain(T("menu.rating"));
        expect(labels(nodes)).not.toContain(T("cmd.annot.tag"));
      }
    } finally {
      off();
    }
  });
});

describe("目录树右键菜单", () => {
  it("“设为素材库”：子目录按 dir 登记，“全部图片”一行按 root 登记", async () => {
    const { buildDirMenu } = await import("./contextMenu");
    const { libraryAdd } = await import("../ipc/api");
    const nodes = buildDirMenu("a/b");
    expect(labels(nodes)).toEqual([T("menu.dir.newChild"), T("menu.dir.rename"), T("menu.dir.trash"), "-", T("annot.makeLibrary")]);
    (nodes[4] as Item).run();
    expect(libraryAdd).toHaveBeenLastCalledWith({ kind: "dir", rel: "a/b" });
    (buildDirMenu("")[1] as Item).run();
    expect(libraryAdd).toHaveBeenLastCalledWith({ kind: "root" });
  });

  it("根目录一行只有“新建子文件夹”与“设为素材库”", async () => {
    const { buildDirMenu } = await import("./contextMenu");
    expect(labels(buildDirMenu(""))).toEqual([T("menu.dir.newChild"), T("annot.makeLibrary")]);
  });

  it("素材库目录：重命名与删除置灰，后面带一条置灰的说明项", async () => {
    const { buildDirMenu } = await import("./contextMenu");
    const { useLibrary } = await import("../stores/library");
    useLibrary.setState({ rootLibs: [{ id: 1, rel: "lib" }], rootInboxRel: null });
    const nodes = buildDirMenu("lib") as Item[];
    expect(labels(nodes)).toEqual([T("menu.dir.newChild"), T("menu.dir.rename"), T("menu.dir.trash"), T("dir.guard.library"), "-", T("annot.makeLibrary")]);
    expect(nodes.filter((n) => n.kind === "item").map((n) => n.enabled)).toEqual([true, false, false, false, true]);
    useLibrary.setState({ rootLibs: [], rootInboxRel: null });
  });

  it("“移到废纸篓”：非递归或扫描未完成时张数未知（null），递归且扫完取目录下张数", async () => {
    const { buildDirMenu } = await import("./contextMenu");
    const dirOps = await import("./dirOps");
    const spy = vi.spyOn(dirOps, "trashDir").mockResolvedValue();
    const entry = (relPath: string) => [relPath, { relPath }] as never;
    const root = (recursive: boolean) => ({ generation: 1, kind: "folder", path: "/r", name: "r", recursive, focus: null }) as never;
    const trash = () => (buildDirMenu("a")[2] as Item).run();
    useCatalog.setState({ root: root(false), scanning: false, entries: new Map([entry("a/x.png")]) });
    trash();
    expect(spy).toHaveBeenLastCalledWith("a", null);
    useCatalog.setState({ root: root(true), scanning: true });
    trash();
    expect(spy).toHaveBeenLastCalledWith("a", null);
    useCatalog.setState({ scanning: false });
    trash();
    expect(spy).toHaveBeenLastCalledWith("a", 1);
    spy.mockRestore();
    useCatalog.setState({ scanning: false, entries: new Map() });
  });

  it("“新建子文件夹”以该目录为父开始新建", async () => {
    const { buildDirMenu } = await import("./contextMenu");
    const { useDirEdit } = await import("../stores/dirEdit");
    useDirEdit.setState({ edit: null });
    (buildDirMenu("a")[0] as Item).run();
    expect(useDirEdit.getState().edit).toEqual({ kind: "new", parent: "a" });
    useDirEdit.setState({ edit: null });
  });

  it("showDirMenu 把菜单交给 popup", async () => {
    const { showDirMenu } = await import("./contextMenu");
    vi.mocked(popup).mockClear();
    showDirMenu("a");
    expect(vi.mocked(popup).mock.calls[0][0].map((n) => (n.kind === "item" ? n.label : "-"))).toEqual([
      T("menu.dir.newChild"), T("menu.dir.rename"), T("menu.dir.trash"), "-", T("annot.makeLibrary"),
    ]);
  });
});

describe("素材库右键菜单", () => {
  const lib = { id: 7, name: "素材", path: "/lib", count: 3, state: "ready", isDefault: false } as never;
  it("第一项“查找重复图片…”打开查重对话框，带库 id 与名字", async () => {
    const { useDupDialog } = await import("../stores/dupDialog");
    useDupDialog.setState({ lib: null });
    const [first] = buildLibraryMenu(lib);
    expect(first).toMatchObject({ kind: "item", label: t("menu.findDuplicates"), enabled: true });
    (first as { run(): void }).run();
    expect(useDupDialog.getState().lib).toEqual({ id: 7, name: "素材" });
    useDupDialog.setState({ lib: null });
  });
  it("素材库离线时置灰", () => {
    const [first] = buildLibraryMenu({ ...(lib as object), state: "offline" } as never);
    expect(first).toMatchObject({ enabled: false });
  });
});

describe("buildStartLibraryMenu", () => {
  const lib = { id: 7, name: "素材", path: "/r", count: 1, state: "ready", isDefault: false, thumbs: [] } as never;
  it("start_library_menu_has_no_find_duplicates", () => {
    const nodes = buildStartLibraryMenu(lib);
    expect(labels(nodes)).toEqual([t("menu.setDefaultLibrary"), t("menu.removeLibrary")]);
    expect(find(nodes, t("menu.setDefaultLibrary"))).toMatchObject({ enabled: true });
  });
  it("默认库的“设为默认”置灰", () => {
    const nodes = buildStartLibraryMenu({ ...(lib as object), isDefault: true } as never);
    expect(find(nodes, t("menu.setDefaultLibrary"))).toMatchObject({ enabled: false });
  });
});
