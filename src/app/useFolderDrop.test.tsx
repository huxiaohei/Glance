// @vitest-environment jsdom
import { act, renderHook } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

type Payload =
  | { type: "enter" | "over"; paths?: string[]; position: { x: number; y: number } }
  | { type: "leave" }
  | { type: "drop"; paths: string[]; position: { x: number; y: number } };
const hooks = vi.hoisted(() => ({
  handler: null as null | ((e: { payload: unknown }) => void),
  own: false,
  dropOnSearch: vi.fn(() => Promise.resolve()),
}));
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({
    onDragDropEvent: (h: (e: { payload: unknown }) => void) => {
      hooks.handler = h;
      return Promise.resolve(() => {});
    },
  }),
}));
vi.mock("./openFolder", () => ({ openFolder: vi.fn(() => Promise.resolve()) }));
vi.mock("./searchDrop", async (orig) => ({
  ...(await orig<typeof import("./searchDrop")>()),
  dropOnSearch: hooks.dropOnSearch,
}));
vi.mock("./nativeDrag", () => ({ isOwnDragActive: () => hooks.own }));

const { useFolderDrop } = await import("./useFolderDrop");
const { openFolder } = await import("./openFolder");
const { useSearchDropOver } = await import("./searchDrop");

const pos = { x: 10, y: 10 };
const send = (payload: Payload) => act(() => hooks.handler!({ payload }));

describe("useFolderDrop", () => {
  beforeEach(() => {
    hooks.handler = null;
    hooks.own = false;
    document.body.innerHTML = "";
    vi.unstubAllGlobals();
    hooks.dropOnSearch.mockClear();
    vi.mocked(openFolder).mockClear();
  });

  it("enter 显示描边，drop 打开第一个路径", async () => {
    const { result } = renderHook(() => useFolderDrop());
    await act(async () => {});
    send({ type: "enter", paths: ["/a"], position: pos });
    expect(result.current).toBe(true);
    send({ type: "drop", paths: ["/a", "/b"], position: pos });
    expect(result.current).toBe(false);
    expect(openFolder).toHaveBeenCalledWith("/a");
  });

  it("自己的拖拽进行中收到 enter / drop：不显示描边，不调用 openFolder", async () => {
    const { result } = renderHook(() => useFolderDrop());
    await act(async () => {});
    hooks.own = true;
    send({ type: "enter", paths: ["/a"], position: pos });
    expect(result.current).toBe(false);
    send({ type: "over", position: pos });
    expect(result.current).toBe(false);
    send({ type: "drop", paths: ["/a"], position: pos });
    expect(result.current).toBe(false);
    expect(openFolder).not.toHaveBeenCalled();
  });

  it("自己的拖拽开始前已有描边：leave 照样清掉", async () => {
    const { result } = renderHook(() => useFolderDrop());
    await act(async () => {});
    send({ type: "enter", paths: ["/a"], position: pos });
    expect(result.current).toBe(true);
    hooks.own = true;
    send({ type: "leave" });
    expect(result.current).toBe(false);
  });

  it("自己的拖拽结束后收到 drop：照常打开", async () => {
    const { result } = renderHook(() => useFolderDrop());
    await act(async () => {});
    hooks.own = true;
    send({ type: "drop", paths: ["/a"], position: pos });
    hooks.own = false;
    send({ type: "enter", paths: ["/b"], position: pos });
    expect(result.current).toBe(true);
    send({ type: "drop", paths: ["/b"], position: pos });
    expect(openFolder).toHaveBeenCalledTimes(1);
    expect(openFolder).toHaveBeenCalledWith("/b");
  });
});

/** 真实的落点判断：搜索框在 CSS 像素 (100,10)-(300,40)；jsdom 不是 macOS，走“物理像素除以缩放”的分支。 */
function mountBox() {
  document.body.innerHTML = "<div data-search-box></div>";
  const el = document.querySelector("[data-search-box]") as HTMLElement;
  el.getBoundingClientRect = () => ({ left: 100, top: 10, right: 300, bottom: 40, width: 200, height: 30, x: 100, y: 10, toJSON() {} });
  vi.stubGlobal("devicePixelRatio", 2);
}

describe("useFolderDrop 与搜索框", () => {
  it("落在搜索框上（物理像素 2 倍）：交给 dropOnSearch，不打开文件夹；悬停时记下 over，落下后清掉", async () => {
    mountBox();
    renderHook(() => useFolderDrop());
    await act(async () => {});
    send({ type: "over", position: { x: 400, y: 50 } });
    expect(useSearchDropOver.getState().over).toBe(true);
    send({ type: "drop", paths: ["/a.png", "/b"], position: { x: 400, y: 50 } });
    expect(hooks.dropOnSearch).toHaveBeenCalledWith("/a.png");
    expect(openFolder).not.toHaveBeenCalled();
    expect(useSearchDropOver.getState().over).toBe(false);
  });

  it("落点在搜索框外（把物理像素当 CSS 像素会误判的位置）：照常打开；leave 清掉 over", async () => {
    mountBox();
    renderHook(() => useFolderDrop());
    await act(async () => {});
    send({ type: "over", position: { x: 400, y: 50 } });
    send({ type: "leave" });
    expect(useSearchDropOver.getState().over).toBe(false);
    send({ type: "drop", paths: ["/a"], position: { x: 150, y: 50 } });
    expect(hooks.dropOnSearch).not.toHaveBeenCalled();
    expect(openFolder).toHaveBeenCalledWith("/a");
  });
});
