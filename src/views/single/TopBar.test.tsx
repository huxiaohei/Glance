// @vitest-environment jsdom
import { act, fireEvent, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useListView } from "../../stores/listView";
import { useCatalog } from "../../stores/catalog";
import { topView, useNav } from "../../stores/nav";
import { stopRename, useRename } from "../../stores/rename";
import { useSingleUi } from "../../stores/singleUi";
import { t } from "../../i18n";
import { useBasket } from "../../stores/basket";
import { formatDay } from "../../lib/shotTime";
import TopBar from "./TopBar";

vi.mock("../../ipc/api");

beforeEach(() => {
  useCatalog.getState().reset();
  useNav.getState().reset();
  stopRename();
  const c = useCatalog.getState();
  c.begin({ generation: 1, kind: "folder", path: "/r", name: "r", recursive: true, focus: null });
  c.apply({ type: "batch", generation: 1, entries: [{ id: 1, relPath: "sub/赵云.png", size: 1, mtimeMs: 1 }] });
});

describe("TopBar 重命名", () => {
  it("对比篮来源时双击文件名不开始重命名", () => {
    useNav.getState().openCompare();
    useNav.getState().openSingle(1, "basket");
    const { container } = render(<TopBar id={1} />);
    fireEvent.doubleClick(container.querySelector(".topbar-name")!);
    expect(useRename.getState().id).toBeNull();
  });

  it("重命名期间文件名处是输入框；双击文件名开始重命名", () => {
    const { container } = render(<TopBar id={1} />);
    expect(container.querySelector("input")).toBeNull();
    fireEvent.doubleClick(container.querySelector(".topbar-name")!);
    expect(useRename.getState().id).toBe(1);
    const input = container.querySelector(".topbar-path input") as HTMLInputElement;
    expect(input.value).toBe("赵云.png");
    expect(container.querySelector(".topbar-name")).toBeNull();
    act(() => stopRename());
    expect(container.querySelector("input")).toBeNull();
    expect(container.querySelector(".topbar-name")!.textContent).toBe("赵云.png");
  });
});

describe("TopBar 按钮焦点", () => {
  it("在按钮上按下指针被 preventDefault，点击仍然触发命令", () => {
    const { container } = render(<TopBar id={1} />);
    const btn = container.querySelector<HTMLButtonElement>(".topbar-info")!;
    const notCancelled = fireEvent.mouseDown(btn);
    expect(notCancelled).toBe(false);
    const back = container.querySelector<HTMLButtonElement>(".topbar-back")!;
    expect(fireEvent.mouseDown(back)).toBe(false);
    const before = useSingleUi.getState().infoOpen;
    fireEvent.click(btn);
    expect(useSingleUi.getState().infoOpen).toBe(!before);
  });
});

describe("TopBar 对比按钮", () => {
  it("篮空时禁用，N=2 显示“对比 · 2”并可进入对比", () => {
    useBasket.setState({ order: [], items: new Map(), missing: new Set() });
    const { container, rerender } = render(<TopBar id={1} />);
    const btn = container.querySelector<HTMLButtonElement>(".compare-btn")!;
    expect(btn.disabled).toBe(true);
    act(() => useBasket.setState({ order: [1, 2] }));
    rerender(<TopBar id={1} />);
    expect(btn.textContent).toBe(t("basket.button", { n: 2 }));
    expect(btn.disabled).toBe(false);
    expect(fireEvent.mouseDown(btn)).toBe(false);
    fireEvent.click(btn);
    expect(topView().kind).toBe("compare");
  });
});

describe("TopBar 按天分组时的日期", () => {
  const DAY = 86400000;
  const nov3 = Date.UTC(2026, 10, 3, 9);
  const day = (c: HTMLElement) => c.querySelector<HTMLElement>(".topbar-day");
  const hl = (c: HTMLElement) => day(c)?.classList.contains("dir-changed") ?? false;

  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    useCatalog.getState().reset();
    useNav.getState().reset();
    stopRename();
    const c = useCatalog.getState();
    c.begin({ generation: 1, kind: "folder", path: "/r", name: "r", recursive: true, focus: null });
    c.apply({
      type: "batch", generation: 1,
      entries: [1, 2, 3].map((id) => ({ id, relPath: `${id === 3 ? "b" : "a"}/${id}.png`, size: 1, mtimeMs: 1 })),
    });
    c.apply({
      type: "dims", generation: 1,
      items: [
        { id: 1, w: 1, h: 1, shot: nov3 },
        { id: 2, w: 1, h: 1, shot: nov3 + 1000 },
        { id: 3, w: 1, h: 1, shot: nov3 - DAY },
      ],
    });
    c.apply({ type: "metaProgress", generation: 1, done: 3, total: 3, finished: true });
    useListView.setState({ sort: "shotTime", groupBy: "day" });
  });
  afterEach(() => {
    vi.useRealTimers();
    useListView.setState({ sort: "name", groupBy: "dir" });
  });

  it("按天分组、来源文件夹：显示日期；同一天换目录不高亮日期与目录名", () => {
    useNav.getState().openSingle(1);
    const { container, rerender } = render(<TopBar id={1} />);
    expect(day(container)!.textContent).toBe(formatDay("2026-11-03"));
    expect(hl(container)).toBe(false);
    // 同一天另一目录的图：条目 3 换成同一天
    act(() => useCatalog.getState().apply({ type: "dims", generation: 1, items: [{ id: 3, w: 1, h: 1, shot: nov3 + 5000 }] }));
    rerender(<TopBar id={3} />);
    expect(day(container)!.textContent).toBe(formatDay("2026-11-03"));
    expect(hl(container)).toBe(false);
    expect(container.querySelector(".topbar-dir.dir-changed")).toBeNull();
  });

  it("切到另一天的图：日期高亮，1 秒后消失", () => {
    useNav.getState().openSingle(1);
    const { container, rerender } = render(<TopBar id={1} />);
    rerender(<TopBar id={3} />);
    expect(day(container)!.textContent).toBe(formatDay("2026-11-02"));
    expect(hl(container)).toBe(true);
    expect(container.querySelector(".topbar-dir.dir-changed")).toBeNull();
    act(() => void vi.advanceTimersByTime(999));
    expect(hl(container)).toBe(true);
    act(() => void vi.advanceTimersByTime(2));
    expect(hl(container)).toBe(false);
  });

  it("分组由按目录翻成按天、当前图不变：日期出现但不高亮；随后切到另一天的图才高亮", () => {
    useListView.setState({ groupBy: "dir" });
    useNav.getState().openSingle(1);
    const { container, rerender } = render(<TopBar id={1} />);
    expect(day(container)).toBeNull();
    act(() => useListView.setState({ groupBy: "day" }));
    expect(day(container)!.textContent).toBe(formatDay("2026-11-03"));
    expect(hl(container)).toBe(false);
    rerender(<TopBar id={3} />);
    expect(hl(container)).toBe(true);
  });

  it("来源为 basket 或 selection：没有日期", () => {
    useNav.getState().openCompare();
    useNav.getState().openSingle(1, "basket");
    const a = render(<TopBar id={1} />);
    expect(day(a.container)).toBeNull();
    a.unmount();
    useNav.getState().reset();
    useNav.getState().openSingle(1, "selection");
    const b = render(<TopBar id={1} />);
    expect(day(b.container)).toBeNull();
  });

  it("按目录分组：没有日期，目录变化仍高亮目录名", () => {
    useListView.setState({ groupBy: "dir" });
    useNav.getState().openSingle(1);
    const { container, rerender } = render(<TopBar id={1} />);
    expect(day(container)).toBeNull();
    rerender(<TopBar id={3} />);
    expect(container.querySelector(".topbar-dir.dir-changed")).not.toBeNull();
  });
});
