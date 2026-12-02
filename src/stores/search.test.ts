import { beforeEach, describe, expect, it } from "vitest";
import type { SearchEvent } from "../ipc/types";
import { emptyQuery } from "../lib/searchQuery";
import { useSearch } from "./search";

beforeEach(() => useSearch.getState().reset());

describe("useSearch", () => {
  it("初始为空闲", () => {
    const s = useSearch.getState();
    expect(s.active).toBe(false);
    expect(s.barOpen).toBe(false);
    expect(s.mode).toBe("idle");
    expect(s.inPlace).toBeNull();
    expect(s.session).toBeNull();
    expect(s.stash).toBeNull();
    expect(s.editingSmart).toBeNull();
    expect(s.progress).toBeNull();
  });
  it("setQuery 有内容即 active 并打开筛选条，清空查询则不 active", () => {
    useSearch.getState().setQuery({ ...emptyQuery({ kind: "folder" }), text: "猫" });
    expect(useSearch.getState().active).toBe(true);
    expect(useSearch.getState().barOpen).toBe(true);
    useSearch.getState().setQuery(emptyQuery({ kind: "folder" }));
    expect(useSearch.getState().active).toBe(false);
  });
  it("openBar 只开条，不算搜索中", () => {
    useSearch.getState().openBar();
    expect(useSearch.getState().barOpen).toBe(true);
    expect(useSearch.getState().active).toBe(false);
  });
  it("clear 复位查询（保留范围）、收起并清掉结果与编辑状态，暂存保留", () => {
    const s = useSearch.getState();
    s.setQuery({ text: "猫", scope: { kind: "all" }, rating: { min: 3 } });
    s.setMode("session");
    s.setInPlace({ ids: new Set([1]), score: new Map([[1, 5]]), pending: 0, offline: 0 });
    s.setSession({ pending: 1, offline: 0 }, 7);
    s.setEditingSmart(4);
    s.setProgress({ done: 1, total: 2 });
    s.setStash({ any: "thing" } as never);
    s.clear();
    const n = useSearch.getState();
    expect(n.query).toEqual({ text: "", scope: { kind: "all" } });
    expect(n.active).toBe(false);
    expect(n.barOpen).toBe(false);
    expect(n.mode).toBe("idle");
    expect(n.inPlace).toBeNull();
    expect(n.session).toBeNull();
    expect(n.editingSmart).toBeNull();
    expect(n.progress).toEqual({ done: 1, total: 2 }); // 建索引进度与搜索无关
    expect(n.stash).not.toBeNull();
  });
  it("progress 事件：未完成记下，完成清掉", () => {
    const s = useSearch.getState();
    s.apply({ type: "progress", done: 1, total: 4 });
    expect(useSearch.getState().progress).toEqual({ done: 1, total: 4 });
    s.apply({ type: "progress", done: 4, total: 4 });
    expect(useSearch.getState().progress).toBeNull();
  });
  it("sessionCounts 只认当前搜索会话", () => {
    const s = useSearch.getState();
    s.setSession({ pending: 0, offline: 0 }, 7);
    s.apply({ type: "sessionCounts", generation: 6, pending: 9, offline: 9 });
    expect(useSearch.getState().session).toEqual({ pending: 0, offline: 0 });
    s.apply({ type: "sessionCounts", generation: 7, pending: 3, offline: 1 });
    expect(useSearch.getState().session).toEqual({ pending: 3, offline: 1 });
  });
  it("dupProgress 事件只在查重运行期间记下，结束后清掉；不认识的事件不改状态", () => {
    useSearch.getState().apply({ type: "dupProgress", done: 1, total: 9 });
    expect(useSearch.getState().dupProgress).toBeNull();
    useSearch.getState().setDupRunning(true);
    useSearch.getState().apply({ type: "dupProgress", done: 2, total: 9 });
    expect(useSearch.getState().dupProgress).toEqual({ done: 2, total: 9 });
    const before = useSearch.getState();
    useSearch.getState().apply({ type: "changed", roots: [0] });
    useSearch.getState().apply({ type: "nope" } as unknown as SearchEvent);
    expect(useSearch.getState()).toBe(before);
    useSearch.getState().setDupRunning(false);
    expect(useSearch.getState().dupProgress).toBeNull();
  });
});
