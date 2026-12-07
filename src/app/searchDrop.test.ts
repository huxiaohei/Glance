// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import { searchProbePath } from "../ipc/api";
import { useLibrary } from "../stores/library";
import { useSearch } from "../stores/search";
import { dropOnSearch, dropTargetsSearch } from "./searchDrop";

vi.mock("../ipc/api");

function box(rect: { left: number; top: number; width: number; height: number }, parentClass = "") {
  document.body.innerHTML = `<div class="${parentClass}"><div data-search-box></div></div>`;
  const el = document.querySelector("[data-search-box]") as HTMLElement;
  el.getBoundingClientRect = () => ({ ...rect, right: rect.left + rect.width, bottom: rect.top + rect.height, x: rect.left, y: rect.top, toJSON() {} });
}

beforeEach(() => {
  document.body.innerHTML = "";
  useSearch.getState().reset();
  useLibrary.setState({ libraries: [], rootLibs: [] });
  vi.mocked(searchProbePath).mockReset();
});

describe("dropTargetsSearch", () => {
  it("落点在搜索框矩形内为真，边外为假", () => {
    box({ left: 100, top: 10, width: 200, height: 30 });
    expect(dropTargetsSearch({ x: 150, y: 20 })).toBe(true);
    expect(dropTargetsSearch({ x: 100, y: 10 })).toBe(true);
    expect(dropTargetsSearch({ x: 99, y: 20 })).toBe(false);
    expect(dropTargetsSearch({ x: 150, y: 41 })).toBe(false);
  });

  it("Windows：落点是物理像素，按 devicePixelRatio 换成 CSS 像素", () => {
    box({ left: 100, top: 10, width: 200, height: 30 });
    vi.stubGlobal("devicePixelRatio", 2);
    expect(dropTargetsSearch({ x: 300, y: 40 }, false)).toBe(true);
    expect(dropTargetsSearch({ x: 150, y: 20 }, false)).toBe(false);
    vi.unstubAllGlobals();
  });

  it("macOS：wry 给的已是逻辑点（Tauri 只是包成 PhysicalPosition），不除 devicePixelRatio", () => {
    box({ left: 100, top: 10, width: 200, height: 30 });
    vi.stubGlobal("devicePixelRatio", 2);
    expect(dropTargetsSearch({ x: 150, y: 20 }, true)).toBe(true);
    expect(dropTargetsSearch({ x: 400, y: 50 }, true)).toBe(false);
    vi.unstubAllGlobals();
  });

  it("没有搜索框或网格被盖住（隐藏）时为假", () => {
    expect(dropTargetsSearch({ x: 1, y: 1 })).toBe(false);
    box({ left: 0, top: 0, width: 200, height: 30 }, "grid-hidden");
    expect(dropTargetsSearch({ x: 10, y: 10 })).toBe(false);
  });
});

describe("dropOnSearch", () => {
  it("没有素材库：范围按默认（当前文件夹），不设成全部素材库", async () => {
    vi.mocked(searchProbePath).mockResolvedValue({ probe: 3, label: "a.png", kind: "file" });
    await dropOnSearch("/x/a.png");
    expect(useSearch.getState().query.scope).toEqual({ kind: "folder" });
  });

  it("把路径交给 searchProbePath，成功后加相似条件、范围改为全部素材库", async () => {
    useLibrary.setState({ libraries: [{ id: 1, name: "L", path: "/l", count: 1, state: "ready", isDefault: true, thumbs: [] }] });
    vi.mocked(searchProbePath).mockResolvedValue({ probe: 3, label: "a.png", kind: "file" });
    await dropOnSearch("/x/a.png");
    expect(searchProbePath).toHaveBeenCalledWith("/x/a.png");
    const q = useSearch.getState().query;
    expect(q.similar).toEqual({ probe: 3, label: "a.png" });
    expect(q.scope).toEqual({ kind: "all" });
  });

  it("读不出：不改查询", async () => {
    vi.mocked(searchProbePath).mockRejectedValue("notImage");
    await dropOnSearch("/x/a.txt");
    expect(useSearch.getState().query.similar).toBeUndefined();
  });
});
