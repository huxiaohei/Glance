import { beforeEach, describe, expect, it, vi } from "vitest";
import type { SearchEvent, SmartFolder } from "../ipc/types";
import { emptyQuery } from "../lib/searchQuery";

vi.mock("../ipc/api", () => ({ smartList: vi.fn(), smartCounts: vi.fn() }));
import { smartCounts, smartList } from "../ipc/api";
import { useSmart } from "./smart";

const f = (id: number, name = `f${id}`): SmartFolder => ({ id, name, query: emptyQuery({ kind: "all" }) });
beforeEach(() => {
  useSmart.setState({ items: [], counts: new Map() });
  vi.mocked(smartList).mockReset();
  vi.mocked(smartCounts).mockReset();
});

describe("useSmart", () => {
  it("smartFolders 事件替换清单并丢掉已删除文件夹的计数", () => {
    useSmart.setState({ counts: new Map([[1, 5], [2, 6]]) });
    useSmart.getState().apply({ type: "smartFolders", items: [f(2)] });
    expect(useSmart.getState().items).toEqual([f(2)]);
    expect([...useSmart.getState().counts]).toEqual([[2, 6]]);
  });
  it("smartCounts 事件更新计数", () => {
    useSmart.getState().apply({ type: "smartFolders", items: [f(1), f(2)] });
    useSmart.getState().apply({ type: "smartCounts", items: [{ id: 1, count: 3 }, { id: 2, count: 0 }] });
    expect(useSmart.getState().counts.get(1)).toBe(3);
    expect(useSmart.getState().counts.get(2)).toBe(0);
    useSmart.getState().apply({ type: "smartCounts", items: [{ id: 1, count: 4 }] });
    expect(useSmart.getState().counts.get(1)).toBe(4);
    expect(useSmart.getState().counts.has(2)).toBe(false);
  });
  it("未知事件返回原状态", () => {
    const before = useSmart.getState();
    useSmart.getState().apply({ type: "progress", done: 1, total: 2 });
    useSmart.getState().apply({ type: "nope" } as unknown as SearchEvent);
    expect(useSmart.getState()).toBe(before);
  });
  it("init 拉一次清单与计数；先到的事件不被旧快照覆盖", async () => {
    vi.mocked(smartList).mockResolvedValue([f(1), f(2)]);
    vi.mocked(smartCounts).mockResolvedValue([{ id: 1, count: 1 }, { id: 2, count: 2 }]);
    useSmart.getState().apply({ type: "smartCounts", items: [{ id: 1, count: 9 }] });
    await useSmart.getState().init();
    expect(useSmart.getState().items).toEqual([f(1), f(2)]);
    expect(useSmart.getState().counts.get(1)).toBe(9);
    expect(useSmart.getState().counts.get(2)).toBe(2);
  });
  it("init 失败静默，保持原状", async () => {
    vi.mocked(smartList).mockRejectedValue("x");
    vi.mocked(smartCounts).mockRejectedValue("x");
    await expect(useSmart.getState().init()).resolves.toBeUndefined();
    expect(useSmart.getState().items).toEqual([]);
  });
});
