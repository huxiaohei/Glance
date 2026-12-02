// @vitest-environment jsdom
import { act, fireEvent, render } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { searchPick } from "../ipc/api";
import { emptyQuery } from "../lib/searchQuery";
import type { ImageEntry } from "../lib/deriveList";
import { useFilterUi } from "../stores/filterUi";
import { useNav } from "../stores/nav";
import { useSearch } from "../stores/search";
import { useThumbs } from "../stores/thumbs";
import ThumbCell from "../views/grid/ThumbCell";
import { findCommand } from "./commands";
import {
  cancelEyedropper, onEyedropperClick, onEyedropperDoubleClick, onEyedropperPointerDown,
  resetEyedropper, startEyedropper, useEyedropper,
} from "./eyedropper";
import { registerSearchCommands } from "./searchCommands";
import { registerGridCommands } from "../views/grid/gridCommands";

vi.mock("../ipc/api");
vi.mock("./batchMode", () => ({ enterBatch: vi.fn() }));
vi.mock("./fileOps", () => ({ opTargets: () => [] }));
vi.mock("../views/edit/editCommands", () => ({ enterEdit: vi.fn() }));

const entry: ImageEntry = { id: 7, relPath: "a.jpg", dir: "", name: "a.jpg", size: 10, mtimeMs: 5 };
const flush = () => act(async () => void (await new Promise((r) => setTimeout(r, 0))));

function renderCell() {
  useThumbs.setState({ ready: new Map([[7, { tier: 320, v: "1" }]]) });
  const r = render(
    <div onPointerDownCapture={onEyedropperPointerDown} onClickCapture={onEyedropperClick} onDoubleClickCapture={onEyedropperDoubleClick}>
      <ThumbCell entry={entry} cell={200} selected={false} focused={false} />
    </div>,
  );
  const img = r.container.querySelector("img")!;
  return { ...r, img };
}
/** 缩略图 200×200 的格子里放一张 naturalW×naturalH 的图（contain）。 */
function size(img: HTMLImageElement, naturalWidth: number, naturalHeight: number) {
  Object.defineProperty(img, "naturalWidth", { value: naturalWidth, configurable: true });
  Object.defineProperty(img, "naturalHeight", { value: naturalHeight, configurable: true });
  img.getBoundingClientRect = () => ({ left: 10, top: 20, width: 200, height: 200, right: 210, bottom: 220, x: 10, y: 20, toJSON() {} });
}

beforeEach(() => {
  resetEyedropper();
  useFilterUi.getState().close();
  useSearch.getState().reset();
  useNav.getState().reset();
  vi.mocked(searchPick).mockReset().mockResolvedValue("#E0457B");
});

describe("吸管", () => {
  it("点缩略图中心：按格内比例调 searchPick(id, 0.5, 0.5)，写入十六进制并退出吸管、弹层回来", async () => {
    const { img } = renderCell();
    size(img, 200, 200);
    startEyedropper(null, { x: 5, y: 6 });
    fireEvent.click(img, { clientX: 110, clientY: 120 });
    await flush();
    expect(searchPick).toHaveBeenCalledWith(7, 0.5, 0.5);
    expect(useSearch.getState().query.colors).toEqual([{ target: { hex: "#E0457B" }, closeness: 0.5, minShare: 0.1 }]);
    expect(useEyedropper.getState().active).toBe(false);
    expect(useFilterUi.getState().open).toEqual({ pop: "color", anchor: { x: 5, y: 6 }, index: 0 });
  });

  it("非方图（200×100 在 200×200 格里居中）：坐标按图本身算，不按格子", async () => {
    const { img } = renderCell();
    size(img, 200, 100); // 图占 y 从 70 到 170（视口 20+50 .. 20+150）
    startEyedropper(null, { x: 0, y: 0 });
    fireEvent.click(img, { clientX: 10 + 50, clientY: 20 + 50 + 25 }); // 图内 (0.25, 0.25)
    await flush();
    expect(searchPick).toHaveBeenCalledWith(7, 0.25, 0.25);
  });

  it("点在留白上不取色，吸管保持", async () => {
    const { img } = renderCell();
    size(img, 200, 100);
    startEyedropper(null, { x: 0, y: 0 });
    fireEvent.click(img, { clientX: 110, clientY: 20 + 10 });
    await flush();
    expect(searchPick).not.toHaveBeenCalled();
    expect(useEyedropper.getState().active).toBe(true);
  });

  it("没有取到颜色（后端返回 null）时吸管保持", async () => {
    vi.mocked(searchPick).mockResolvedValue(null);
    const { img } = renderCell();
    size(img, 100, 100);
    startEyedropper(null, { x: 0, y: 0 });
    fireEvent.click(img, { clientX: 110, clientY: 120 });
    await flush();
    expect(useEyedropper.getState().active).toBe(true);
    expect(useSearch.getState().query.colors).toBeUndefined();
  });

  it("吸管中按下不改选中、不触发加入对比的按钮；没开吸管时一切照旧", async () => {
    const { container, img } = renderCell();
    size(img, 100, 100);
    startEyedropper(null, { x: 0, y: 0 });
    const cell = container.querySelector(".thumb-cell")!;
    const down = new MouseEvent("pointerdown", { bubbles: true, cancelable: true });
    fireEvent(cell, down);
    expect(down.defaultPrevented).toBe(true);
    const dbl = new MouseEvent("dblclick", { bubbles: true, cancelable: true });
    fireEvent(cell, dbl);
    expect(dbl.defaultPrevented).toBe(true);
    useEyedropper.setState({ active: false });
    const down2 = new MouseEvent("pointerdown", { bubbles: true, cancelable: true });
    fireEvent(cell, down2);
    expect(down2.defaultPrevented).toBe(false);
  });

  it("取色后紧跟的双击不进入单张视图", async () => {
    const { container, img } = renderCell();
    size(img, 100, 100);
    startEyedropper(null, { x: 0, y: 0 });
    fireEvent.click(img, { clientX: 110, clientY: 120 });
    await flush();
    fireEvent.doubleClick(container.querySelector(".thumb-cell")!);
    expect(useNav.getState().stack?.length ?? 1).toBe(1);
  });

  it("Esc 是命令表里的命令：退出吸管并让弹层回来，且排在 select.clear 与 search.clear 之前", () => {
    const offs = [registerGridCommands(), registerSearchCommands()];
    try {
      useSearch.getState().setQuery({ ...emptyQuery({ kind: "all" }), text: "x" });
      startEyedropper(1, { x: 1, y: 2 });
      const esc = { key: "Escape", metaKey: false, ctrlKey: false, shiftKey: false, altKey: false };
      const cmd = findCommand(esc, "grid", false, true);
      expect(cmd?.id).toBe("search.eyedropperCancel");
      cmd!.run({ repeat: false } as never);
      expect(useEyedropper.getState().active).toBe(false);
      expect(useFilterUi.getState().open).toEqual({ pop: "color", anchor: { x: 1, y: 2 }, index: 1 });
      expect(findCommand(esc, "grid", false, true)?.id).not.toBe("search.eyedropperCancel");
    } finally {
      offs.forEach((f) => f());
    }
  });

  it("cancelEyedropper 在没开吸管时什么也不做", () => {
    cancelEyedropper();
    expect(useFilterUi.getState().open).toBeNull();
  });
});
