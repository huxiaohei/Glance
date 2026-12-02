// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { SearchEvent } from "../ipc/types";

let handler: (e: SearchEvent) => void = () => {};
const unlisten = vi.fn();
const smartList = vi.fn(() => Promise.resolve([]));
const smartCounts = vi.fn(() => Promise.resolve([]));
vi.mock("../ipc/api", () => ({
  searchQuery: vi.fn(),
  smartList: () => smartList(),
  smartCounts: () => smartCounts(),
  onSearchEvent: (h: (e: SearchEvent) => void) => {
    handler = h;
    return Promise.resolve(unlisten);
  },
}));
const onSearchChanged = vi.fn();
vi.mock("./searchActions", () => ({ onSearchChanged: () => onSearchChanged(), startInPlaceSync: () => () => {} }));

const { startSearchSync } = await import("./searchSync");
const { useSearch } = await import("../stores/search");
const { useSmart } = await import("../stores/smart");

beforeEach(() => {
  vi.clearAllMocks();
  useSearch.getState().reset();
  useSmart.setState({ items: [], counts: new Map() });
});

describe("startSearchSync", () => {
  it("启动时初始化智能文件夹并分发事件", async () => {
    const stop = startSearchSync();
    await vi.waitFor(() => expect(smartList).toHaveBeenCalled());
    await vi.waitFor(() => expect(handler).toBeDefined());
    handler({ type: "progress", done: 1, total: 4 });
    expect(useSearch.getState().progress).toEqual({ done: 1, total: 4 });
    handler({ type: "smartCounts", items: [{ id: 5, count: 7 }] });
    expect(useSmart.getState().counts.get(5)).toBe(7);
    handler({ type: "changed", roots: [1] });
    expect(onSearchChanged).toHaveBeenCalledTimes(1);
    stop();
    await vi.waitFor(() => expect(unlisten).toHaveBeenCalled());
  });
});
