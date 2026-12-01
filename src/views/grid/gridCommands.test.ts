import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { allCommands } from "../../app/commands";
import type { ImageList } from "../../lib/deriveList";
import { layoutGrid } from "../../lib/gridLayout";
import { selectOnly } from "../../lib/selection";
import { useGridCtx } from "../../stores/gridCtx";
import { topView, useNav } from "../../stores/nav";
import { useSelection } from "../../stores/selection";
import { registerGridCommands } from "./gridCommands";
import { enterBatch } from "../../app/batchMode";
import { enterEdit } from "../edit/editCommands";
import { useBatch } from "../../stores/batch";

vi.mock("../../ipc/api");
vi.mock("../../app/batchMode", () => ({ enterBatch: vi.fn() }));
vi.mock("../../app/fileOps", () => ({
  opTargets: () => useGridCtx.getState().list.ids.filter((id) => useSelection.getState().ids.has(id)),
}));
vi.mock("../edit/editCommands", () => ({ enterEdit: vi.fn() }));

// 两组各三张；两列：[1 2] [3] | [4 5] [6]
const list: ImageList = {
  ids: [1, 2, 3, 4, 5, 6],
  groups: [
    { key: "", start: 0, count: 3, total: 3 },
    { key: "sub", start: 3, count: 3, total: 3 },
  ],
  groupBy: "dir",
};
const layout = layoutGrid(list, 208, 100);
const reveal = vi.fn();

const run = (id: string, shift = false, repeat = false) => {
  const cmd = allCommands().find((c) => c.id === id);
  if (!cmd) throw new Error(`no command ${id}`);
  cmd.run({ shift, repeat });
};
const ids = () => [...useSelection.getState().ids].sort((a, b) => a - b);

let off = () => {};
beforeEach(() => {
  useGridCtx.setState({ list, layout, reveal });
  useSelection.getState().clear();
  reveal.mockClear();
  off = registerGridCommands();
});
afterEach(() => off());

describe("gridCommands", () => {
  it("注册的命令只在网格视图生效，输入框内不触发", () => {
    const mine = allCommands().filter((c) => c.id.startsWith("nav.") || c.id.startsWith("select."));
    expect(mine.map((c) => c.id).sort()).toEqual(
      ["nav.down", "nav.end", "nav.home", "nav.left", "nav.right", "nav.up", "select.all", "select.clear"],
    );
    for (const c of mine) {
      expect(c.views).toEqual(["grid"]);
      expect(c.allowInInput).toBeFalsy();
    }
    expect(allCommands().find((c) => c.id === "nav.left")!.keys).toEqual(["ArrowLeft", "Shift+ArrowLeft"]);
  });

  it("注销后命令消失", () => {
    off();
    off = () => {};
    expect(allCommands().some((c) => c.id === "nav.left")).toBe(false);
  });

  it("没有焦点时按方向键，焦点落到第一张", () => {
    run("nav.down");
    const s = useSelection.getState();
    expect(s.focus).toBe(1);
    expect(ids()).toEqual([1]);
    expect(reveal).toHaveBeenCalledWith(1);
  });

  it("右键移动焦点并只选中它，同时调用 reveal", () => {
    useSelection.getState().set(selectOnly(3));
    run("nav.right");
    expect(useSelection.getState().focus).toBe(4);
    expect(ids()).toEqual([4]);
    expect(reveal).toHaveBeenCalledWith(4);
  });

  it("上下按列移动，跨分组；Home / End 到首尾", () => {
    useSelection.getState().set(selectOnly(2));
    run("nav.down");
    expect(useSelection.getState().focus).toBe(3);
    run("nav.down");
    expect(useSelection.getState().focus).toBe(4);
    run("nav.end");
    expect(useSelection.getState().focus).toBe(6);
    run("nav.home");
    expect(useSelection.getState().focus).toBe(1);
  });

  it("Shift + 下 从锚点扩展选中", () => {
    useSelection.getState().set(selectOnly(1));
    run("nav.down", true);
    const s = useSelection.getState();
    expect(s.focus).toBe(3);
    expect(s.anchor).toBe(1);
    expect(ids()).toEqual([1, 2, 3]);
  });

  it("焦点不在当前布局里（被筛掉或折叠）时落到第一张", () => {
    useSelection.getState().set(selectOnly(99));
    run("nav.left");
    expect(useSelection.getState().focus).toBe(1);
  });

  it("列表为空时什么都不做", () => {
    const empty: ImageList = { ids: [], groups: [], groupBy: "dir" };
    useGridCtx.setState({ list: empty, layout: layoutGrid(empty, 208, 100) });
    run("nav.right");
    expect(useSelection.getState().focus).toBeNull();
    expect(reveal).not.toHaveBeenCalled();
  });

  it("Mod+A 先选当前组再选全部", () => {
    useSelection.getState().set(selectOnly(5));
    run("select.all");
    expect(ids()).toEqual([4, 5, 6]);
    run("select.all");
    expect(ids()).toEqual([1, 2, 3, 4, 5, 6]);
    expect(allCommands().find((c) => c.id === "select.all")!.keys).toEqual(["Mod+A"]);
  });

  it("Esc 清空选中", () => {
    useSelection.getState().set(selectOnly(2));
    run("select.clear");
    const s = useSelection.getState();
    expect(s.ids.size).toBe(0);
    expect(s.focus).toBeNull();
    expect(allCommands().find((c) => c.id === "select.clear")!.keys).toEqual(["Escape"]);
  });

  it("按住 Esc 的自动重复不清空选中", () => {
    useSelection.getState().set(selectOnly(2));
    run("select.clear", false, true);
    expect(ids()).toEqual([2]);
  });

  it("焦点所在分组已折叠时回车不打开单张视图", () => {
    useNav.getState().reset();
    // sub 组折叠：它的项不在列表里
    const collapsed: ImageList = {
      ids: [1, 2, 3],
      groups: [
        { key: "", start: 0, count: 3, total: 3 },
        { key: "sub", start: 3, count: 0, total: 3 },
      ],
      groupBy: "dir",
    };
    useGridCtx.setState({ list: collapsed, layout: layoutGrid(collapsed, 208, 100) });
    useSelection.getState().set(selectOnly(5));
    run("grid.open");
    expect(topView()).toEqual({ kind: "grid" });
    // 对照：焦点在展开的分组里时打开
    useSelection.getState().set(selectOnly(2));
    run("grid.open");
    expect(topView()).toEqual({ kind: "single", source: "folder", id: 2 });
    useNav.getState().reset();
  });
});

describe("gridCommands：批量入口", () => {
  const sel = (...ids: number[]) => {
    let s = selectOnly(ids[0]);
    for (const id of ids.slice(1)) s = { ...s, ids: new Set([...s.ids, id]) };
    useSelection.getState().set({ ...s, focus: ids[0] });
  };
  afterEach(() => {
    useBatch.setState({ job: null, progress: null });
    vi.mocked(enterBatch).mockClear();
    vi.mocked(enterEdit).mockClear();
    useNav.getState().reset();
  });

  it("grid.edit 绑定 E；选中 ≥ 2 张时等同批量压缩，ids 按网格顺序，焦点取网格焦点", () => {
    expect(allCommands().find((c) => c.id === "grid.edit")!.keys).toEqual(["E"]);
    useSelection.getState().set({ ...selectOnly(5), ids: new Set([5, 2]), focus: 5 });
    run("grid.edit");
    expect(enterBatch).toHaveBeenCalledWith([2, 5], 5, "compress");
    expect(enterEdit).not.toHaveBeenCalled();
  });

  it("grid.batchConvert：转格式页签", () => {
    useSelection.getState().set({ ...selectOnly(3), ids: new Set([3, 1]), focus: 3 });
    run("grid.batchConvert");
    expect(enterBatch).toHaveBeenCalledWith([1, 3], 3, "convert");
  });

  it("选中 1 张：进入单张视图并在对应页签编辑", () => {
    sel(4);
    run("grid.edit");
    expect(enterBatch).not.toHaveBeenCalled();
    expect(topView()).toEqual({ kind: "single", source: "folder", id: 4 });
    expect(enterEdit).toHaveBeenCalledWith(4, undefined);
    run("grid.batchConvert");
    expect(enterEdit).toHaveBeenLastCalledWith(4, "convert");
  });

  it("批量进行中批量命令不执行", () => {
    sel(1, 2);
    useBatch.setState({ job: 1, progress: { done: 0, total: 2, failed: 0 } });
    run("grid.edit");
    run("grid.batchCompress");
    run("grid.batchConvert");
    expect(enterBatch).not.toHaveBeenCalled();
  });

  it("没有选中时 E 不做事；批量命令没有快捷键", () => {
    run("grid.edit");
    expect(enterBatch).not.toHaveBeenCalled();
    expect(enterEdit).not.toHaveBeenCalled();
    expect(allCommands().find((c) => c.id === "grid.batchCompress")!.keys).toEqual([]);
  });

  it("没有选中时批量命令处理当前列表里的全部图片，从第一张开始", () => {
    run("grid.batchCompress");
    expect(enterBatch).toHaveBeenLastCalledWith([1, 2, 3, 4, 5, 6], 1, "compress");
    run("grid.batchConvert");
    expect(enterBatch).toHaveBeenLastCalledWith([1, 2, 3, 4, 5, 6], 1, "convert");
  });

  it("没有选中、列表里只有一张：进入单张编辑", () => {
    useGridCtx.setState({ list: { ids: [7], groups: [{ key: "", start: 0, count: 1, total: 1 }], groupBy: "dir" } });
    run("grid.batchCompress");
    expect(enterBatch).not.toHaveBeenCalled();
    expect(enterEdit).toHaveBeenCalledWith(7, "compress");
  });

  it("没有选中、列表为空：不做事", () => {
    useGridCtx.setState({ list: { ids: [], groups: [], groupBy: "dir" } });
    run("grid.batchCompress");
    expect(enterBatch).not.toHaveBeenCalled();
    expect(enterEdit).not.toHaveBeenCalled();
  });
});
