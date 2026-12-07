// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../ipc/api", () => ({
  fsMkdir: vi.fn(),
  fsRenameDir: vi.fn(),
  fsTrashDir: vi.fn(),
  fsOpenSubdir: vi.fn(),
  fsUndoToken: vi.fn(),
  fsUndo: vi.fn(),
  fsMove: vi.fn(),
  fsCopy: vi.fn(),
  fsRename: vi.fn(),
  fsTrash: vi.fn(),
  clipboardCopyImage: vi.fn(),
  clipboardCopyPaths: vi.fn(),
  reveal: vi.fn(),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn() }));
vi.mock("../views/common/ConfirmPrompt", () => ({ askConfirm: vi.fn() }));
vi.mock("./openFolder", () => ({ openFolder: vi.fn() }));

import { setLanguage, t } from "../i18n";
import { fsMkdir, fsOpenSubdir, fsRenameDir, fsTrashDir, fsUndoToken } from "../ipc/api";
import { useCatalog } from "../stores/catalog";
import { useListView } from "../stores/listView";
import { useToast } from "../stores/toast";
import { askConfirm } from "../views/common/ConfirmPrompt";
import { createDir, openSubdir, renameDir, trashDir } from "./dirOps";
import { undoToken } from "./fileOps";

const toast = () => useToast.getState().current;

beforeEach(() => {
  setLanguage("zh-CN");
  vi.clearAllMocks();
  useToast.setState({ current: null });
  useListView.setState({ dirFilter: null });
  useCatalog.setState({ dirs: new Set(), dirsVersion: 0 });
});

describe("createDir", () => {
  it("成功后选中新目录并提示可撤销", async () => {
    vi.mocked(fsMkdir).mockResolvedValue({ token: 3, dir: "a/新建文件夹" });
    expect(await createDir("a", "新建文件夹")).toBeNull();
    expect(fsMkdir).toHaveBeenCalledWith("a", "新建文件夹");
    expect(useListView.getState().dirFilter).toBe("a/新建文件夹");
    expect(useCatalog.getState().dirs.has("a/新建文件夹")).toBe(true);
    expect(toast()?.text).toBe(t("dir.created", { name: "新建文件夹" }));
    expect(toast()?.actions?.[0].label).toBe(t("fs.undo"));
  });

  it("同名返回 exists，不提示", async () => {
    vi.mocked(fsMkdir).mockRejectedValue("exists");
    expect(await createDir("", "x")).toBe("exists");
    expect(toast()).toBeNull();
  });
});

describe("renameDir", () => {
  it("目录筛选跟着换前缀", async () => {
    useListView.setState({ dirFilter: "a/b" });
    vi.mocked(fsRenameDir).mockResolvedValue({ token: 4, dir: "c" });
    expect(await renameDir("a", "c")).toBeNull();
    expect(useListView.getState().dirFilter).toBe("c/b");
    expect(toast()?.text).toBe(t("dir.renamed", { name: "c" }));
  });

  it("改名事件先于应答到达（筛选已换过）时，按调用前的筛选换前缀", async () => {
    useListView.setState({ dirFilter: "a/b" });
    vi.mocked(fsRenameDir).mockImplementation(async () => {
      useListView.setState({ dirFilter: "c/b" }); // 事件已让筛选跟过去
      return { token: 4, dir: "c" };
    });
    expect(await renameDir("a", "c")).toBeNull();
    expect(useListView.getState().dirFilter).toBe("c/b");
  });

  it("应答先到：本地先把目录换名，之后其他变化不会把筛选清掉", async () => {
    useCatalog.setState({ dirs: new Set(["a", "a/b", "z"]), dirsVersion: 1 });
    useListView.setState({ dirFilter: "a" });
    vi.mocked(fsRenameDir).mockResolvedValue({ token: 4, dir: "c" });
    expect(await renameDir("a", "c")).toBeNull();
    expect([...useCatalog.getState().dirs].sort()).toEqual(["c", "c/b", "z"]);
    expect(useListView.getState().dirFilter).toBe("c");
    useCatalog.setState((s) => ({ listVersion: s.listVersion + 1 }));
    expect(useListView.getState().dirFilter).toBe("c");
  });

  it("无关的筛选不动；失败返回错误码", async () => {
    useListView.setState({ dirFilter: "z" });
    vi.mocked(fsRenameDir).mockResolvedValueOnce({ token: 4, dir: "c" });
    await renameDir("a", "c");
    expect(useListView.getState().dirFilter).toBe("z");
    vi.mocked(fsRenameDir).mockRejectedValueOnce("notAllowed");
    expect(await renameDir("a", "d")).toBe("notAllowed");
  });
});

describe("trashDir", () => {
  it("有图先确认，取消则不调用", async () => {
    vi.mocked(askConfirm).mockResolvedValue(false);
    await trashDir("a", 3);
    expect(askConfirm).toHaveBeenCalled();
    expect(fsTrashDir).not.toHaveBeenCalled();
  });

  it("确认后删除，筛选在其下则置空，提示可撤销", async () => {
    vi.mocked(askConfirm).mockResolvedValue(true);
    useListView.setState({ dirFilter: "a/b" });
    vi.mocked(fsTrashDir).mockResolvedValue({ token: 5, dir: "a" });
    await trashDir("a", 3);
    expect(useListView.getState().dirFilter).toBeNull();
    expect(toast()?.text).toBe(t("dir.trashed", { name: "a" }));
    expect(toast()?.actions?.[0].label).toBe(t("fs.undo"));
  });

  it("张数未知（null）也确认，用“全部内容”文案；取消则不调用", async () => {
    vi.mocked(askConfirm).mockResolvedValue(false);
    await trashDir("a", null);
    expect(vi.mocked(askConfirm).mock.calls[0][0].body).toBe(t("dir.trash.confirmBodyUnknown", { name: "a" }));
    expect(fsTrashDir).not.toHaveBeenCalled();
  });

  it("没有图片时不确认，但要求后端核对确实是空的", async () => {
    vi.mocked(fsTrashDir).mockResolvedValue({ token: 5, dir: "a" });
    await trashDir("a", 0);
    expect(askConfirm).not.toHaveBeenCalled();
    expect(fsTrashDir).toHaveBeenCalledWith("a", true);
    expect(toast()?.text).toBe(t("dir.trashed", { name: "a" }));
  });

  it("没有图片但里面有别的文件（notEmpty）：按“全部内容”确认后再删", async () => {
    vi.mocked(fsTrashDir).mockRejectedValueOnce("notEmpty").mockResolvedValueOnce({ token: 6, dir: "a" });
    vi.mocked(askConfirm).mockResolvedValue(true);
    await trashDir("a", 0);
    expect(vi.mocked(askConfirm).mock.calls[0][0].body).toBe(t("dir.trash.confirmBodyUnknown", { name: "a" }));
    expect(vi.mocked(fsTrashDir).mock.calls).toEqual([["a", true], ["a", false]]);
    expect(toast()?.text).toBe(t("dir.trashed", { name: "a" }));
  });

  it("notEmpty 后取消确认：不再调用，也不提示", async () => {
    vi.mocked(fsTrashDir).mockRejectedValueOnce("notEmpty");
    vi.mocked(askConfirm).mockResolvedValue(false);
    await trashDir("a", 0);
    expect(fsTrashDir).toHaveBeenCalledTimes(1);
    expect(toast()).toBeNull();
  });

  it("notAllowed 提示守卫文字（不区分种类时用素材库那句）", async () => {
    vi.mocked(fsTrashDir).mockRejectedValue("notAllowed");
    await trashDir("a", 0);
    expect(toast()?.text).toBe(t("dir.guard.library"));
  });
});

describe("撤销与打开", () => {
  it("撤销新建遇到 notEmpty 显示对应原因", async () => {
    vi.mocked(fsUndoToken).mockResolvedValue({ kind: "mkdir", done: 0, failed: [{ name: "x", code: "notEmpty" }], superseded: false });
    await undoToken(3);
    expect(toast()?.details?.[0]).toContain(t("fs.err.notEmpty"));
  });

  it("撤销成功用目录专属文案", async () => {
    vi.mocked(fsUndoToken).mockResolvedValue({ kind: "renameDir", done: 1, failed: [], superseded: false });
    await undoToken(3);
    expect(toast()?.text).toBe(t("fs.undo.renameDir"));
  });

  it("openSubdir 调用后端", async () => {
    vi.mocked(fsOpenSubdir).mockResolvedValue(undefined);
    await openSubdir("a/b");
    expect(fsOpenSubdir).toHaveBeenCalledWith("a/b");
  });
});
