// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { LibraryEvent } from "../ipc/types";

let handler: (e: LibraryEvent) => void = () => {};
const unlisten = vi.fn();
const libraryList = vi.fn();
const libraryPoke = vi.fn(() => Promise.resolve());
vi.mock("../ipc/api", () => ({
  libraryList: () => libraryList(),
  libraryPoke: () => libraryPoke(),
  onLibraryEvent: (h: (e: LibraryEvent) => void) => {
    handler = h;
    return Promise.resolve(unlisten);
  },
}));

// librarySync → libraryActions 会连带载入这两个模块，它们在载入时就要用到上面没模拟的接口
vi.mock("./fileOps", () => ({ errorText: vi.fn(), pickDirectory: vi.fn(), undoLast: vi.fn() }));
vi.mock("./openFolder", () => ({ openFolder: vi.fn() }));

const { startLibrarySync } = await import("./librarySync");
const { useLibrary } = await import("../stores/library");
const { useAnnots } = await import("../stores/annots");

beforeEach(() => {
  vi.clearAllMocks();
  libraryList.mockResolvedValue([{ id: 1, name: "a", path: "/a", count: 0, state: "ready", isDefault: true }]);
  useLibrary.setState({ libraries: [], generation: 0, rootLibs: [], tags: null });
  useAnnots.setState({ generation: 0, map: new Map() });
});

describe("startLibrarySync", () => {
  it("启动时取一次清单并分发事件", async () => {
    const stop = startLibrarySync();
    await vi.waitFor(() => expect(useLibrary.getState().libraries).toHaveLength(1));
    useAnnots.getState().begin(1);
    handler({ type: "annots", generation: 1, items: [{ id: 9, tags: [] }] });
    expect(useAnnots.getState().map.has(9)).toBe(true);
    useLibrary.getState().setTags([]);
    handler({ type: "tags" });
    expect(useLibrary.getState().tags).toBeNull();
    stop();
  });
  it("notice 事件：提示条按代码给文字，带上素材库名", async () => {
    const { useToast } = await import("../stores/toast");
    const { t, setLanguage } = await import("../i18n");
    setLanguage("zh-CN");
    const stop = startLibrarySync();
    await vi.waitFor(() => expect(useLibrary.getState().libraries).toHaveLength(1));
    for (const code of ["restored", "merged", "readOnly", "writeFailed", "inboxFailed"] as const) {
      handler({ type: "notice", code, library: 1 });
      expect(useToast.getState().current?.text).toBe(t(`library.notice.${code}`, { name: "a" }));
    }
    stop();
  });
  it("窗口获得焦点时 poke，停止后不再 poke 并取消订阅", async () => {
    const stop = startLibrarySync();
    await vi.waitFor(() => expect(libraryList).toHaveBeenCalled());
    window.dispatchEvent(new Event("focus"));
    expect(libraryPoke).toHaveBeenCalledTimes(1);
    stop();
    await vi.waitFor(() => expect(unlisten).toHaveBeenCalled());
    window.dispatchEvent(new Event("focus"));
    expect(libraryPoke).toHaveBeenCalledTimes(1);
  });
});
