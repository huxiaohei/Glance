// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../ipc/api", () => ({
  recentsNote: vi.fn(async () => {}),
  thumbsWant: vi.fn(async () => []),
  fsMove: vi.fn(),
  fsCopy: vi.fn(),
  fsRecentTargets: vi.fn(async () => []),
  libraryAdd: vi.fn(),
  openPath: vi.fn(),
  thumbsSubscribe: vi.fn(),
  recentsList: vi.fn(async () => []),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(async () => null) }));
vi.mock("./nativeMenu", () => ({ popup: vi.fn(async () => {}) }));
vi.mock("./searchActions", () => ({ refreshSearch: vi.fn() }));
vi.mock("./openSession", () => ({
  createOpener: () => vi.fn(async () => ({ error: null, superseded: false })),
}));

import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { recentsNote } from "../ipc/api";
import type { RootInfo } from "../ipc/types";
import { useCatalog } from "../stores/catalog";
import { useNav } from "../stores/nav";
import { useSelection } from "../stores/selection";
import { useSettings } from "../stores/settings";
import { buildDirMenu } from "./contextMenu";
import { pickAndTransfer, pickDirectory } from "./fileOps";
import { refreshFolder } from "./openFolder";
import { canPaste } from "./paste";
import { flushRecents, startRecentsSync } from "./recentsSync";
import { refreshSearch } from "./searchActions";

const folder: RootInfo = { generation: 1, kind: "folder", path: "/r", name: "r", recursive: true, focus: null };
const search: RootInfo = { generation: 2, kind: "search", path: "", name: "搜索", recursive: true, focus: null };

function openRoot(root: RootInfo) {
  useCatalog.getState().begin(root);
  useCatalog.getState().apply({ type: "batch", generation: root.generation, entries: [{ id: 1, relPath: "a/x.png", size: 1, mtimeMs: 1 }] });
  useCatalog.getState().apply({ type: "done", generation: root.generation, total: 1 });
}

beforeEach(() => {
  useCatalog.getState().reset();
  useNav.getState().reset();
  useSelection.getState().clear();
  useSettings.setState({ open: false });
  vi.mocked(openDialog).mockClear();
  vi.mocked(recentsNote).mockClear();
  vi.mocked(refreshSearch).mockClear();
});

describe("搜索会话里各处的行为（设计 9.3）", () => {
  it("粘贴：文件夹里可以，搜索会话里不可以", () => {
    openRoot(folder);
    expect(canPaste()).toBe(true);
    openRoot(search);
    expect(canPaste()).toBe(false);
  });

  it("最近目录：不汇报搜索会话，文件夹照常汇报", async () => {
    vi.useFakeTimers();
    const stop = startRecentsSync();
    try {
      openRoot(search);
      await vi.advanceTimersByTimeAsync(1500);
      await flushRecents();
      expect(recentsNote).not.toHaveBeenCalled();
      openRoot(folder);
      await vi.advanceTimersByTimeAsync(1500);
      expect(recentsNote).toHaveBeenCalledTimes(1);
    } finally {
      stop();
      vi.useRealTimers();
    }
  });

  it("选目录对话框：文件夹里默认位置是根目录，搜索会话里不传", async () => {
    openRoot(folder);
    await pickDirectory();
    expect(vi.mocked(openDialog).mock.calls[0][0]).toMatchObject({ defaultPath: "/r" });
    openRoot(search);
    await pickDirectory();
    expect(vi.mocked(openDialog).mock.calls[1][0]?.defaultPath).toBeUndefined();
  });

  it("移动 / 复制对话框：搜索会话里不传 defaultPath", async () => {
    openRoot(search);
    useSelection.setState({ ids: new Set([1]), focus: 1 });
    await pickAndTransfer("move");
    expect(openDialog).toHaveBeenCalled();
    expect(vi.mocked(openDialog).mock.calls[0][0]?.defaultPath).toBeUndefined();
  });

  it("刷新：搜索会话里重新求值查询，不打开路径", async () => {
    openRoot(search);
    await refreshFolder();
    expect(refreshSearch).toHaveBeenCalledTimes(1);
    vi.mocked(refreshSearch).mockClear();
    openRoot(folder);
    await refreshFolder();
    expect(refreshSearch).not.toHaveBeenCalled();
  });

  it("右键菜单：目录树行的菜单在搜索会话里没有“设为素材库”", () => {
    openRoot(folder);
    expect(buildDirMenu("a")).toHaveLength(1);
    openRoot(search);
    expect(buildDirMenu("a")).toEqual([]);
  });
});
