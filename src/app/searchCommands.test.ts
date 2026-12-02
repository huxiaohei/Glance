// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { toImageEntry } from "../lib/deriveList";
import { useCatalog } from "../stores/catalog";
import { useGridCtx } from "../stores/gridCtx";
import { useLibrary } from "../stores/library";
import { topView, useNav } from "../stores/nav";
import { useSearch } from "../stores/search";
import { useSelection } from "../stores/selection";
import { findCommand } from "./commands";
import { registerGridCommands } from "../views/grid/gridCommands";
import { registerSearchCommands } from "./searchCommands";
import { registerSearchFocus } from "./searchFocus";

vi.mock("../ipc/api");
vi.mock("./batchMode", () => ({ enterBatch: vi.fn() }));
vi.mock("./fileOps", () => ({ opTargets: () => [] }));
vi.mock("../views/edit/editCommands", () => ({ enterEdit: vi.fn() }));

const keyEv = (key: string, mods: { meta?: boolean; shift?: boolean } = {}) => ({
  key, metaKey: !!mods.meta, ctrlKey: false, shiftKey: !!mods.shift, altKey: false,
});
const cmdFor = (e: ReturnType<typeof keyEv>, view: "grid" | "single", inInput = false) => findCommand(e, view, inInput, true);

let offs: Array<() => void> = [];
let focusSpy: ReturnType<typeof vi.fn<() => void>>;

beforeEach(() => {
  vi.useFakeTimers();
  useSearch.getState().reset();
  useNav.getState().reset();
  useSelection.getState().clear();
  useLibrary.setState({ libraries: [], rootLibs: [] });
  useCatalog.getState().reset();
  useCatalog.getState().begin({ generation: 1, kind: "folder", path: "/r", name: "r", recursive: false, focus: null });
  const entries = new Map([3, 4].map((id) => [id, toImageEntry({ id, relPath: `${id}.png`, name: `${id}.png`, size: 1, mtimeMs: 1, ext: "png" } as never)]));
  useCatalog.setState({ entries });
  useGridCtx.setState({ list: { ids: [3, 4], groups: [{ key: "", start: 0, count: 2, total: 2 }], groupBy: "dir" } });
  focusSpy = vi.fn<() => void>();
  offs = [registerGridCommands(), registerSearchCommands(), registerSearchFocus(focusSpy)];
});
afterEach(() => {
  offs.forEach((o) => o());
  vi.useRealTimers();
});

describe("search.focus（Mod+F）", () => {
  it("网格里：聚焦搜索框并打开筛选条；输入框里也响应", () => {
    const cmd = cmdFor(keyEv("f", { meta: true }), "grid", true)!;
    expect(cmd.id).toBe("search.focus");
    cmd.run({ shift: false, repeat: false });
    expect(focusSpy).toHaveBeenCalledTimes(1);
    expect(useSearch.getState().barOpen).toBe(true);
  });

  it("单张视图里：先回网格再聚焦", () => {
    useNav.getState().openSingle(3);
    expect(topView().kind).toBe("single");
    cmdFor(keyEv("f", { meta: true }), "single")!.run({ shift: false, repeat: false });
    expect(topView().kind).toBe("grid");
    expect(useSearch.getState().barOpen).toBe(true);
    vi.advanceTimersByTime(50);
    expect(focusSpy).toHaveBeenCalledTimes(1);
  });
});

describe("search.focus 与别的输入框", () => {
  it("别的文本输入框（如行内重命名）有焦点时不抢焦点", () => {
    document.body.innerHTML = '<input id="rn" /><textarea id="ta"></textarea><div data-search-box><input id="sb" /></div>';
    const cmd = cmdFor(keyEv("f", { meta: true }), "grid", true)!;
    for (const id of ["rn", "ta"]) {
      (document.getElementById(id) as HTMLElement).focus();
      cmd.run({ shift: false, repeat: false });
    }
    expect(focusSpy).not.toHaveBeenCalled();
    expect(useSearch.getState().barOpen).toBe(false);
    (document.getElementById("sb") as HTMLElement).focus();
    cmd.run({ shift: false, repeat: false });
    expect(focusSpy).toHaveBeenCalledTimes(1);
    document.body.innerHTML = "";
  });
});

describe("search.similar（Mod+Shift+F）", () => {
  it("网格里对焦点图加相似条件，范围按默认", () => {
    useSelection.getState().set({ ids: new Set([4]), focus: 4, anchor: 4 });
    const cmd = cmdFor(keyEv("f", { meta: true, shift: true }), "grid")!;
    expect(cmd.id).toBe("search.similar");
    cmd.run({ shift: true, repeat: false });
    const q = useSearch.getState().query;
    expect(q.similar).toEqual({ id: 4, label: "4.png" });
    expect(q.scope).toEqual({ kind: "folder" });
  });

  it("根在素材库里：范围是全部素材库", () => {
    useLibrary.setState({ rootLibs: [{ id: 1, rel: "" }] });
    useSelection.getState().set({ ids: new Set([4]), focus: 4, anchor: 4 });
    cmdFor(keyEv("f", { meta: true, shift: true }), "grid")!.run({ shift: true, repeat: false });
    expect(useSearch.getState().query.scope).toEqual({ kind: "all" });
  });

  it("单张视图里对当前图查找，并回到网格", () => {
    useNav.getState().openSingle(3);
    cmdFor(keyEv("f", { meta: true, shift: true }), "single")!.run({ shift: true, repeat: false });
    expect(useSearch.getState().query.similar).toEqual({ id: 3, label: "3.png" });
    expect(topView().kind).toBe("grid");
  });

  it("网格里没有焦点图：不做事", () => {
    cmdFor(keyEv("f", { meta: true, shift: true }), "grid")!.run({ shift: true, repeat: false });
    expect(useSearch.getState().query.similar).toBeUndefined();
  });
});

describe("Esc 的先后：先取消选中，再清除搜索", () => {
  it("有选中：select.clear；没有选中且搜索进行中：search.clear；都没有：select.clear（照旧）", () => {
    useSearch.getState().setQuery({ text: "cat", scope: { kind: "folder" } });
    useSelection.getState().set({ ids: new Set([3]), focus: 3, anchor: 3 });
    expect(cmdFor(keyEv("Escape"), "grid")!.id).toBe("select.clear");
    useSelection.getState().clear();
    expect(cmdFor(keyEv("Escape"), "grid")!.id).toBe("search.clear");
    useSearch.getState().reset();
    expect(cmdFor(keyEv("Escape"), "grid")!.id).toBe("select.clear");
  });

  it("search.clear 清空查询；输入框里不响应", () => {
    useSearch.getState().setQuery({ text: "cat", scope: { kind: "folder" } });
    expect(cmdFor(keyEv("Escape"), "grid", true)).toBeNull();
    cmdFor(keyEv("Escape"), "grid")!.run({ shift: false, repeat: false });
    expect(useSearch.getState().active).toBe(false);
  });
});
