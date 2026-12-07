import { beforeEach, describe, expect, it } from "vitest";
import type { LibraryEvent, LibraryInfo } from "../ipc/types";
import { useLibrary } from "./library";

const lib = (id: number): LibraryInfo => ({ id, name: `L${id}`, path: "/p", count: null, state: "ready", isDefault: false, thumbs: [] });
beforeEach(() => useLibrary.setState({ libraries: [], generation: 0, rootLibs: [], rootIsInbox: false, tags: null }));

describe("useLibrary", () => {
  it("Libraries 替换清单", () => {
    useLibrary.getState().apply({ type: "libraries", items: [lib(1)] });
    useLibrary.getState().apply({ type: "libraries", items: [lib(2), lib(3)] });
    expect(useLibrary.getState().libraries.map((l) => l.id)).toEqual([2, 3]);
  });
  it("RootLibs 只收当前代号", () => {
    useLibrary.getState().begin(5);
    useLibrary.getState().apply({ type: "rootLibs", generation: 4, items: [{ id: 1, rel: "" }], inbox: false });
    expect(useLibrary.getState().rootLibs).toEqual([]);
    useLibrary.getState().apply({ type: "rootLibs", generation: 5, items: [{ id: 1, rel: "" }], inbox: false });
    expect(useLibrary.getState().rootLibs).toEqual([{ id: 1, rel: "" }]);
    useLibrary.getState().begin(6);
    expect(useLibrary.getState().rootLibs).toEqual([]);
  });
  it("rootLibs 的 inbox 随同代号更新，旧代号不改，begin 复位", () => {
    const s = useLibrary.getState();
    s.begin(5);
    s.apply({ type: "rootLibs", generation: 4, items: [], inbox: true });
    expect(useLibrary.getState().rootIsInbox).toBe(false);
    s.apply({ type: "rootLibs", generation: 5, items: [], inbox: true });
    expect(useLibrary.getState().rootIsInbox).toBe(true);
    s.begin(5, true);
    expect(useLibrary.getState().rootIsInbox).toBe(true);
    s.begin(6);
    expect(useLibrary.getState().rootIsInbox).toBe(false);
  });
  it("未知类型不改状态", () => {
    const before = useLibrary.getState();
    useLibrary.getState().apply({ type: "nope" } as unknown as LibraryEvent);
    useLibrary.getState().apply({ type: "annots", generation: 1, items: [] });
    expect(useLibrary.getState()).toBe(before);
  });
  it("Tags 事件把 tags 置空", () => {
    useLibrary.getState().setTags([{ name: "a", count: 1, depth: 0 }]);
    useLibrary.getState().apply({ type: "tags" });
    expect(useLibrary.getState().tags).toBeNull();
  });
  it("比当前新的 RootLibs 先缓冲（只留最新），begin 时应用", () => {
    const s = useLibrary.getState();
    s.begin(1);
    s.apply({ type: "rootLibs", generation: 2, items: [{ id: 1, rel: "" }], inbox: false });
    s.apply({ type: "rootLibs", generation: 3, items: [{ id: 2, rel: "a" }], inbox: false });
    expect(useLibrary.getState().rootLibs).toEqual([]);
    s.begin(2);
    expect(useLibrary.getState().rootLibs).toEqual([]);
    s.apply({ type: "rootLibs", generation: 3, items: [{ id: 2, rel: "a" }], inbox: false });
    s.begin(3);
    expect(useLibrary.getState().rootLibs).toEqual([{ id: 2, rel: "a" }]);
  });
  it("keep 刷新保留 rootLibs，新代号第一条替换", () => {
    const s = useLibrary.getState();
    s.begin(1);
    s.apply({ type: "rootLibs", generation: 1, items: [{ id: 1, rel: "" }], inbox: false });
    s.begin(2, true);
    expect(useLibrary.getState().rootLibs).toEqual([{ id: 1, rel: "" }]);
    s.apply({ type: "rootLibs", generation: 2, items: [], inbox: false });
    expect(useLibrary.getState().rootLibs).toEqual([]);
  });
});
