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
});
