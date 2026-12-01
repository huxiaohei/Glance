import { beforeEach, describe, expect, it } from "vitest";
import type { AnnotBrief, LibraryEvent } from "../ipc/types";
import { useAnnots } from "./annots";

const b = (id: number, tags: string[] = []): AnnotBrief => ({ id, tags });
beforeEach(() => useAnnots.setState({ generation: 0, map: new Map() }));

describe("useAnnots", () => {
  it("begin 清空并记下代号", () => {
    useAnnots.getState().begin(1);
    useAnnots.getState().apply({ type: "annots", generation: 1, items: [b(1)] });
    useAnnots.getState().begin(2);
    expect(useAnnots.getState().map.size).toBe(0);
    expect(useAnnots.getState().generation).toBe(2);
  });
  it("丢弃过期代号的事件", () => {
    useAnnots.getState().begin(2);
    useAnnots.getState().apply({ type: "annots", generation: 1, items: [b(1)] });
    useAnnots.getState().apply({ type: "annotsCleared", generation: 1, ids: [1] });
    expect(useAnnots.getState().map.size).toBe(0);
  });
  it("增量覆盖同 id，Cleared 删除", () => {
    const s = useAnnots.getState();
    s.begin(1);
    s.apply({ type: "annots", generation: 1, items: [b(1, ["a"]), b(2)] });
    s.apply({ type: "annots", generation: 1, items: [b(1, ["b"])] });
    expect(useAnnots.getState().map.get(1)?.tags).toEqual(["b"]);
    s.apply({ type: "annotsCleared", generation: 1, ids: [1] });
    expect([...useAnnots.getState().map.keys()]).toEqual([2]);
  });
  it("未知类型不改状态", () => {
    const before = useAnnots.getState();
    useAnnots.getState().apply({ type: "tags" });
    useAnnots.getState().apply({ type: "nope" } as unknown as LibraryEvent);
    expect(useAnnots.getState()).toBe(before);
  });
  it("比当前代号新的事件先缓冲，begin 时按序应用", () => {
    const s = useAnnots.getState();
    s.begin(1);
    s.apply({ type: "annots", generation: 2, items: [b(1, ["a"]), b(2)] });
    s.apply({ type: "annotsCleared", generation: 2, ids: [2] });
    expect(useAnnots.getState().map.size).toBe(0);
    s.begin(2);
    expect([...useAnnots.getState().map.keys()]).toEqual([1]);
  });
  it("缓冲只留最新代号；begin 丢弃更旧的缓冲", () => {
    const s = useAnnots.getState();
    s.begin(1);
    s.apply({ type: "annots", generation: 2, items: [b(1)] });
    s.apply({ type: "annots", generation: 3, items: [b(3)] });
    s.apply({ type: "annots", generation: 2, items: [b(9)] });
    s.begin(3);
    expect([...useAnnots.getState().map.keys()]).toEqual([3]);
    s.apply({ type: "annots", generation: 4, items: [b(4)] });
    s.begin(5);
    expect(useAnnots.getState().map.size).toBe(0);
  });
  it("keep 刷新：保留旧表，新代号第一条 annots 整体替换，之后增量", () => {
    const s = useAnnots.getState();
    s.begin(1);
    s.apply({ type: "annots", generation: 1, items: [b(1), b(2)] });
    s.begin(2, true);
    expect(useAnnots.getState().map.size).toBe(2);
    s.apply({ type: "annots", generation: 2, items: [b(2, ["x"])] });
    expect([...useAnnots.getState().map.keys()]).toEqual([2]);
    s.apply({ type: "annots", generation: 2, items: [b(5)] });
    expect([...useAnnots.getState().map.keys()].sort()).toEqual([2, 5]);
  });
  it("keep 刷新时第一条是空快照也整体替换", () => {
    const s = useAnnots.getState();
    s.begin(1);
    s.apply({ type: "annots", generation: 1, items: [b(1)] });
    s.begin(2, true);
    s.apply({ type: "annots", generation: 2, items: [] });
    expect(useAnnots.getState().map.size).toBe(0);
  });
  it("非 keep 的 begin 立即清空", () => {
    const s = useAnnots.getState();
    s.begin(1);
    s.apply({ type: "annots", generation: 1, items: [b(1)] });
    s.begin(2);
    expect(useAnnots.getState().map.size).toBe(0);
  });
});
