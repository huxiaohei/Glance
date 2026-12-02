// @vitest-environment jsdom
import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { registerFileCommands } from "../../app/fileCommands";
import { pickAndTransfer, trashTargets } from "../../app/fileOps";
import { formatKey } from "../../app/keys";
import { t } from "../../i18n";
import { useCatalog } from "../../stores/catalog";
import { useSelection } from "../../stores/selection";
import { useSearch } from "../../stores/search";
import { selectOnly, toggle } from "../../lib/selection";
import { useBasket } from "../../stores/basket";
import { registerBasketCommands } from "../../app/basketCommands";
import { DEFAULT_SETTINGS, useSettings } from "../../stores/settings";
import StatusBar from "./StatusBar";
import { enterBatch } from "../../app/batchMode";
import { registerGridCommands } from "./gridCommands";
import { useBatch } from "../../stores/batch";
import { useGridCtx } from "../../stores/gridCtx";
import { useThumbs } from "../../stores/thumbs";
import { allCommands } from "../../app/commands";

vi.mock("../../app/fileOps", () => ({ opTargets: () => [1, 2, 3].filter((id) => useSelection.getState().ids.has(id)), trashTargets: vi.fn(), undoLast: vi.fn(), pickAndTransfer: vi.fn(), transferToNewChild: vi.fn() }));
vi.mock("../../app/batchMode", () => ({ enterBatch: vi.fn() }));
vi.mock("../edit/editCommands", () => ({ enterEdit: vi.fn() }));
vi.mock("../../app/keys", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../app/keys")>()),
  IS_MAC: true,
}));

let off = () => {};
afterEach(() => {
  off();
  off = () => {};
  vi.clearAllMocks();
});

describe("StatusBar", () => {
  beforeEach(() => {
    useCatalog.getState().reset();
    useSelection.getState().clear();
    useBasket.setState({ order: [], items: new Map(), missing: new Set() });
  });

  it("篮内有图时显示“对比篮 N 张”，没有则不显示", () => {
    useBasket.setState({ order: [], items: new Map(), missing: new Set() });
    const { rerender } = render(<StatusBar total={3} />);
    expect(screen.queryByText(t("basket.status", { n: 2 }))).toBeNull();
    useBasket.setState({ order: [1, 2] });
    rerender(<StatusBar total={3} />);
    expect(screen.getByText(t("basket.status", { n: 2 }))).toBeTruthy();
  });

  it("显示总数", () => {
    render(<StatusBar total={3} />);
    expect(screen.getByText(t("grid.total", { n: 3 }))).toBeTruthy();
    expect(screen.queryByText(t("status.watchFailed"))).toBeNull();
  });

  it("监听失败时显示提示，总数仍在", () => {
    useCatalog.setState({ watchFailed: true });
    render(<StatusBar total={3} />);
    expect(screen.getByText(t("status.watchFailed"))).toBeTruthy();
    expect(screen.getByText(t("grid.total", { n: 3 }))).toBeTruthy();
  });

  it("有选中时显示已选张数", () => {
    useSelection.getState().set(toggle(selectOnly(1), 2));
    render(<StatusBar total={3} />);
    expect(screen.getByText(t("grid.total", { n: 3 }))).toBeTruthy();
    expect(screen.getByText(t("status.selected", { n: 2 }))).toBeTruthy();
  });

  it("总数与已选数之间渲染 status.sep", () => {
    useSelection.getState().set(selectOnly(1));
    const { container } = render(<StatusBar total={3} />);
    const spans = container.querySelectorAll(".status-counts > span");
    expect(spans[1].textContent).toBe(t("status.sep"));
    expect(container.querySelector(".status-counts")!.textContent).toBe(
      `${t("grid.total", { n: 3 })}${t("status.sep")}${t("status.selected", { n: 1 })}`,
    );
  });

  it("没有选中时不显示已选", () => {
    render(<StatusBar total={3} />);
    expect(screen.queryByText(t("status.selected", { n: 0 }))).toBeNull();
  });

  it("有选中时出现删除按钮，点击调用 trashTargets", () => {
    off = registerFileCommands(true);
    useSelection.getState().set(selectOnly(1));
    render(<StatusBar total={3} />);
    const btn = screen.getByRole("button", { name: t("status.delete") });
    expect(btn.getAttribute("title")).toBe(`${t("cmd.file.trash")} (${formatKey("Mod+Backspace", true)})`);
    fireEvent.click(btn);
    expect(trashTargets).toHaveBeenCalledTimes(1);
  });

  it("查重会话：按钮写明选中张数，点击调用 trashTargets；普通的“删除”按钮不再出现", () => {
    useSearch.getState().setMode("session");
    useSearch.getState().setDup(true);
    useSelection.getState().set({ ids: new Set([1, 2]), focus: null, anchor: null });
    render(<StatusBar total={5} />);
    expect(screen.queryByRole("button", { name: t("status.delete") })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: t("dup.trash", { n: 2 }) }));
    expect(trashTargets).toHaveBeenCalledTimes(1);
    useSearch.getState().reset();
  });

  it("非查重会话没有“移到废纸篓”按钮", () => {
    useSelection.getState().set(selectOnly(1));
    render(<StatusBar total={3} />);
    expect(screen.queryByRole("button", { name: t("dup.trash", { n: 1 }) })).toBeNull();
  });

  it("没有选中时没有删除按钮", () => {
    render(<StatusBar total={3} />);
    expect(screen.queryByRole("button", { name: t("status.delete") })).toBeNull();
  });

  it("有选中时出现移动按钮，点击调用 pickAndTransfer(\"move\")；没有选中时没有", () => {
    off = registerFileCommands(true);
    const { unmount } = render(<StatusBar total={3} />);
    expect(screen.queryByRole("button", { name: t("status.move") })).toBeNull();
    unmount();
    useSelection.getState().set(selectOnly(1));
    render(<StatusBar total={3} />);
    const btn = screen.getByRole("button", { name: t("status.move") });
    expect(btn.getAttribute("title")).toBe(t("cmd.file.moveTo"));
    fireEvent.click(btn);
    expect(pickAndTransfer).toHaveBeenCalledWith("move");
  });

  it("选中一张不在篮里：底部出现加入对比提示（键名取自命令表）；关掉设置后不出现", () => {
    off = registerBasketCommands();
    useSettings.setState({ settings: { ...DEFAULT_SETTINGS } });
    useSelection.getState().set(selectOnly(1));
    const { container, rerender } = render(<StatusBar total={3} />);
    const hints = container.querySelector(".status-bar .key-hints");
    expect(hints).not.toBeNull();
    expect(hints!.textContent).toContain("Space");
    expect(hints!.textContent).toContain(t("hint.basket.add", { n: 1 }));
    act(() => useSettings.setState({ settings: { ...DEFAULT_SETTINGS, showKeyHints: false } }));
    rerender(<StatusBar total={3} />);
    expect(container.querySelector(".key-hints")).toBeNull();
    useSettings.setState({ settings: { ...DEFAULT_SETTINGS } });
  });

  it("选中的已在篮里：提示移出对比与进入对比", () => {
    off = registerBasketCommands();
    useBasket.setState({ order: [1, 2] });
    useSelection.getState().set(selectOnly(1));
    const { container } = render(<StatusBar total={3} />);
    const text = container.querySelector(".key-hints")!.textContent;
    expect(text).toContain(t("hint.basket.remove"));
    expect(text).toContain(t("hint.compare.open", { n: 2 }));
  });

  describe("批量入口", () => {
    beforeEach(() => {
      off = registerGridCommands();
      useGridCtx.setState({ list: { ids: [1, 2, 3], groups: [{ key: "", start: 0, count: 3, total: 3 }], groupBy: "dir" } });
    });
    afterEach(() => useBatch.setState({ job: null, progress: null }));

    it("没有选中：没有压缩 / 转格式按钮", () => {
      render(<StatusBar total={3} />);
      expect(screen.queryByRole("button", { name: t("status.compress") })).toBeNull();
      expect(screen.queryByRole("button", { name: t("status.convert") })).toBeNull();
    });

    it("选中 2 张：点“压缩”进入批量压缩，点“转格式”进入批量转格式", () => {
      useSelection.getState().set({ ...selectOnly(1), ids: new Set([1, 2]), focus: 2 });
      render(<StatusBar total={3} />);
      fireEvent.click(screen.getByRole("button", { name: t("status.compress") }));
      expect(enterBatch).toHaveBeenLastCalledWith([1, 2], 2, "compress");
      fireEvent.click(screen.getByRole("button", { name: t("status.convert") }));
      expect(enterBatch).toHaveBeenLastCalledWith([1, 2], 2, "convert");
    });

    it("选中的全是 HEIC / AVIF：“压缩”禁用，“转格式”可用；混选仍可压缩", () => {
      const e = (id: number, name: string) => ({ id, relPath: name, dir: "", name, size: 1, mtimeMs: 1 });
      useCatalog.setState({ entries: new Map([[1, e(1, "a.heic")], [2, e(2, "b.avif")], [3, e(3, "c.jpg")]]) });
      useSelection.getState().set({ ...selectOnly(1), ids: new Set([1, 2]), focus: 1 });
      const { rerender } = render(<StatusBar total={3} />);
      expect((screen.getByRole("button", { name: t("status.compress") }) as HTMLButtonElement).disabled).toBe(true);
      expect((screen.getByRole("button", { name: t("status.convert") }) as HTMLButtonElement).disabled).toBe(false);
      act(() => useSelection.getState().set({ ...selectOnly(1), ids: new Set([1, 3]), focus: 1 }));
      rerender(<StatusBar total={3} />);
      expect((screen.getByRole("button", { name: t("status.compress") }) as HTMLButtonElement).disabled).toBe(false);
    });

    it("全选 TGA：“压缩”禁用；混选 PNG + TGA 可用", () => {
      const e = (id: number, name: string) => ({ id, relPath: name, dir: "", name, size: 1, mtimeMs: 1 });
      useCatalog.setState({ entries: new Map([[1, e(1, "a.tga")], [2, e(2, "b.TIFF")], [3, e(3, "c.png")]]) });
      useSelection.getState().set({ ...selectOnly(1), ids: new Set([1, 2]), focus: 1 });
      const { rerender } = render(<StatusBar total={3} />);
      expect((screen.getByRole("button", { name: t("status.compress") }) as HTMLButtonElement).disabled).toBe(true);
      act(() => useSelection.getState().set({ ...selectOnly(1), ids: new Set([1, 3]), focus: 1 }));
      rerender(<StatusBar total={3} />);
      expect((screen.getByRole("button", { name: t("status.compress") }) as HTMLButtonElement).disabled).toBe(false);
    });

    it("选中的全在缺组件集合里：压缩、转格式都禁用并提示；E 不进入批量；有一张不在就可用", () => {
      useThumbs.setState({ unavailable: new Map([[1, "noCodec" as const], [2, "noCodec" as const]]) });
      useSelection.getState().set({ ...selectOnly(1), ids: new Set([1, 2]), focus: 1 });
      const { rerender } = render(<StatusBar total={3} />);
      const convert = screen.getByRole("button", { name: t("status.convert") }) as HTMLButtonElement;
      expect(convert.disabled).toBe(true);
      expect(convert.getAttribute("title")).toBe(t("codec.editTip"));
      expect((screen.getByRole("button", { name: t("status.compress") }) as HTMLButtonElement).disabled).toBe(true);
      act(() => allCommands().find((c) => c.id === "grid.edit")!.run({ shift: false, repeat: false }));
      expect(enterBatch).not.toHaveBeenCalled();
      act(() => useSelection.getState().set({ ...selectOnly(1), ids: new Set([1, 3]), focus: 1 }));
      rerender(<StatusBar total={3} />);
      expect((screen.getByRole("button", { name: t("status.convert") }) as HTMLButtonElement).disabled).toBe(false);
      useThumbs.getState().reset();
    });

    it("批量进行中按钮禁用并提示；任务结束后恢复", () => {
      useSelection.getState().set({ ...selectOnly(1), ids: new Set([1, 2]), focus: 1 });
      render(<StatusBar total={3} />);
      act(() => useBatch.setState({ job: 1, progress: { done: 0, total: 2, failed: 0 } }));
      const btn = screen.getByRole("button", { name: t("status.compress") }) as HTMLButtonElement;
      expect(btn.disabled).toBe(true);
      expect(btn.getAttribute("title")).toBe(t("batch.running"));
      act(() => useBatch.setState({ job: null, progress: null }));
      expect(btn.disabled).toBe(false);
    });
  });
});

describe("StatusBar 搜索状态", () => {
  beforeEach(() => {
    useCatalog.getState().reset();
    useSelection.getState().clear();
    useBasket.setState({ order: [], items: new Map(), missing: new Set() });
    useSearch.getState().reset();
  });

  it("搜索中显示结果计数与库数，不显示“共 N 张”", () => {
    useSearch.getState().setMode("session");
    useSearch.getState().setSession({ pending: 0, offline: 0 }, 1);
    render(<StatusBar total={48} libs={2} />);
    expect(screen.getByText(t("search.status.found", { n: 48 }))).toBeTruthy();
    expect(screen.getByText(t("search.status.inLibs", { n: 2 }))).toBeTruthy();
    expect(screen.queryByText(t("grid.total", { n: 48 }))).toBeNull();
    expect(screen.queryByText(t("search.status.pending", { n: 3 }))).toBeNull();
  });

  it("pending 与 offline 大于 0 时追加说明", () => {
    useSearch.getState().setMode("session");
    useSearch.getState().setSession({ pending: 3, offline: 1 }, 1);
    render(<StatusBar total={4} libs={1} />);
    expect(screen.getByText(t("search.status.pending", { n: 3 }))).toBeTruthy();
    expect(screen.getByText(t("search.status.offline", { n: 1 }))).toBeTruthy();
  });

  it("原地过滤用 inPlace 的 pending", () => {
    useSearch.getState().setMode("inPlace");
    useSearch.getState().setInPlace({ ids: new Set([1]), score: new Map(), pending: 2, offline: 0 });
    render(<StatusBar total={1} libs={0} />);
    expect(screen.getByText(t("search.status.pending", { n: 2 }))).toBeTruthy();
    expect(screen.queryByText(t("search.status.inLibs", { n: 0 }))).toBeNull();
  });

  it("非搜索时建索引中显示进度，建完（done == total）消失", () => {
    useSearch.getState().apply({ type: "progress", done: 3210, total: 10000 } as never);
    const { rerender } = render(<StatusBar total={5} />);
    expect(screen.getByText(t("search.status.indexing", { done: (3210).toLocaleString(), total: (10000).toLocaleString() }))).toBeTruthy();
    useSearch.getState().apply({ type: "progress", done: 10000, total: 10000 } as never);
    rerender(<StatusBar total={5} />);
    expect(screen.queryByText(/3,210|3210/)).toBeNull();
    expect(screen.getByText(t("grid.total", { n: 5 }))).toBeTruthy();
  });
});
