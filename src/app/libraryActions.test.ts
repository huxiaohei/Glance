// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../ipc/api");
vi.mock("./openFolder", () => ({ openFolder: vi.fn(async () => null) }));
vi.mock("./fileOps", async (importOriginal) => {
  const real = await importOriginal<typeof import("./fileOps")>();
  return { ...real, pickDirectory: vi.fn() };
});

import { setLanguage, t } from "../i18n";
import { fsUndoToken, libraryAdd, libraryRemove, librarySetInbox, tagDelete, tagRename } from "../ipc/api";
import type { LibraryInfo } from "../ipc/types";
import { useCatalog } from "../stores/catalog";
import { useLibrary } from "../stores/library";
import { useToast } from "../stores/toast";
import { pickDirectory } from "./fileOps";
import { addLibrary, deleteTag, noticeText, openLibrary, pickAndAddLibrary, removeLibrary, renameTag, setInboxName } from "./libraryActions";
import { openFolder } from "./openFolder";

const lib = (o: Partial<LibraryInfo>): LibraryInfo => ({ id: 1, name: "参考", path: "/r/参考", count: 3, state: "ready", isDefault: true, thumbs: [], ...o });
const toast = () => useToast.getState().current;

beforeEach(() => {
  setLanguage("zh-CN");
  vi.clearAllMocks();
  useToast.setState({ current: null });
  useLibrary.setState({ libraries: [lib({}), lib({ id: 2, name: "旧盘", path: "/v/旧盘", state: "offline", isDefault: false })] });
});
afterEach(() => useLibrary.setState({ libraries: [] }));

describe("addLibrary 在搜索会话里", () => {
  beforeEach(() => useCatalog.setState({ root: { generation: 2, kind: "search", path: "", name: "s", recursive: true, focus: null } }));
  afterEach(() => useCatalog.getState().reset());

  it.each([{ kind: "root" }, { kind: "dir", rel: "a" }] as const)("%o 目标什么也不做", async (target) => {
    await addLibrary(target);
    expect(libraryAdd).not.toHaveBeenCalled();
    expect(toast()).toBeNull();
  });

  it("按路径登记（系统对话框选的）照常", async () => {
    vi.mocked(libraryAdd).mockResolvedValue(lib({ name: "新库" }));
    await addLibrary({ kind: "path", path: "/x" });
    expect(libraryAdd).toHaveBeenCalledWith({ kind: "path", path: "/x" });
  });

  it("新建素材库（new）照常，参数原样传出", async () => {
    vi.mocked(libraryAdd).mockResolvedValue(lib({ name: "素材" }));
    await addLibrary({ kind: "new", parent: "/p", name: "素材" });
    expect(libraryAdd).toHaveBeenCalledWith({ kind: "new", parent: "/p", name: "素材" });
  });
});

describe("addLibrary", () => {
  it("成功：提示“已设为素材库”", async () => {
    vi.mocked(libraryAdd).mockResolvedValue(lib({ name: "新库" }));
    await addLibrary({ kind: "dir", rel: "a/b" });
    expect(libraryAdd).toHaveBeenCalledWith({ kind: "dir", rel: "a/b" });
    expect(toast()?.text).toBe(t("library.added", { name: "新库" }));
  });

  it.each(["forbidden", "notFound", "notWritable", "alreadyAdded", "unavailable", "invalidName", "exists"] as const)("LibError %s 的提示文字", async (code) => {
    vi.mocked(libraryAdd).mockRejectedValue({ code });
    await addLibrary({ kind: "root" });
    expect(toast()?.text).toBe(t(`library.err.${code}`));
  });

  it("嵌套：提示里带上那个素材库的名字", async () => {
    vi.mocked(libraryAdd).mockRejectedValue({ code: "nested", name: "参考" });
    await addLibrary({ kind: "root" });
    expect(toast()?.text).toBe(t("library.err.nested", { name: "参考" }));
  });

  it("不认识的错误：通用失败文字", async () => {
    vi.mocked(libraryAdd).mockRejectedValue("boom");
    await addLibrary({ kind: "root" });
    expect(toast()?.text).toBe(t("fs.err.other"));
  });
});

describe("pickAndAddLibrary", () => {
  it("系统对话框选了目录：按 path 登记", async () => {
    vi.mocked(pickDirectory).mockResolvedValue("/x/y");
    vi.mocked(libraryAdd).mockResolvedValue(lib({ name: "y" }));
    await pickAndAddLibrary();
    expect(libraryAdd).toHaveBeenCalledWith({ kind: "path", path: "/x/y" });
  });
  it("取消：什么也不做", async () => {
    vi.mocked(pickDirectory).mockResolvedValue(null);
    await pickAndAddLibrary();
    expect(libraryAdd).not.toHaveBeenCalled();
  });
});

describe("removeLibrary", () => {
  it("提示“已移除素材库，标注仍保存在文件夹里”，撤销按号调用 fsUndoToken", async () => {
    vi.mocked(libraryRemove).mockResolvedValue(7);
    vi.mocked(fsUndoToken).mockResolvedValue({ kind: "annotate", done: 1, failed: [], superseded: false });
    await removeLibrary(1);
    expect(libraryRemove).toHaveBeenCalledWith(1);
    expect(toast()?.text).toBe("已移除素材库，标注仍保存在文件夹里");
    const undo = toast()?.actions?.find((a) => a.label === t("fs.undo"));
    expect(undo).toBeDefined();
    undo!.run();
    await vi.waitFor(() => expect(fsUndoToken).toHaveBeenCalledWith(7));
  });

  it("后端拒绝（返回 null）：失败提示，没有撤销", async () => {
    vi.mocked(libraryRemove).mockResolvedValue(null);
    await removeLibrary(2);
    expect(toast()?.text).toBe(t("library.removeFailed", { name: "旧盘" }));
    expect(toast()?.actions ?? []).toHaveLength(0);
  });
});

describe("openLibrary", () => {
  it("用 LibraryInfo.path 打开", async () => {
    await openLibrary(1);
    expect(openFolder).toHaveBeenCalledWith("/r/参考");
  });
  it("离线的库不打开，提示找不到文件夹", async () => {
    await openLibrary(2);
    expect(openFolder).not.toHaveBeenCalled();
    expect(toast()?.text).toBe(t("library.offline", { name: "旧盘" }));
  });
  it("不认识的号：什么也不做", async () => {
    await openLibrary(99);
    expect(openFolder).not.toHaveBeenCalled();
  });
});

describe("renameTag / deleteTag", () => {
  it("改名：提示改了几张，带撤销", async () => {
    vi.mocked(tagRename).mockResolvedValue({ token: 5, snapshot: 1, done: 12, skipped: [] });
    await renameTag("角色", "人物");
    expect(tagRename).toHaveBeenCalledWith("角色", "人物");
    expect(toast()?.text).toBe(t("tags.renamed", { n: 12 }));
    expect(toast()?.actions?.[0].label).toBe(t("fs.undo"));
  });

  it("skipped 非空时提示里列出跳过的素材库", async () => {
    vi.mocked(tagRename).mockResolvedValue({ token: 5, snapshot: 1, done: 3, skipped: ["旧盘", "网盘"] });
    await renameTag("a", "b");
    expect(toast()?.text).toBe(t("tags.renamed", { n: 3 }) + t("annot.sep") + t("tags.skipped", { names: "旧盘、网盘" }));
  });

  it("删除：调用 tagDelete，提示与撤销", async () => {
    vi.mocked(tagDelete).mockResolvedValue({ token: 6, snapshot: 2, done: 4, skipped: [] });
    await deleteTag("场景");
    expect(tagDelete).toHaveBeenCalledWith("场景");
    expect(toast()?.text).toBe(t("tags.deleted", { n: 4 }));
    expect(toast()?.actions?.[0].label).toBe(t("fs.undo"));
  });

  it("没改到任何图（没有撤销号）：没有撤销按钮", async () => {
    vi.mocked(tagDelete).mockResolvedValue({ token: null, snapshot: null, done: 0, skipped: ["旧盘"] });
    await deleteTag("场景");
    expect(toast()?.actions ?? []).toHaveLength(0);
    expect(toast()?.text).toContain("旧盘");
  });
});

describe("setInboxName", () => {
  it("成功返回规范后的名字；不合法返回错误码", async () => {
    vi.mocked(librarySetInbox).mockResolvedValue("素材");
    expect(await setInboxName(" 素材 ")).toEqual({ name: "素材" });
    expect(librarySetInbox).toHaveBeenCalledWith(" 素材 ");
    vi.mocked(librarySetInbox).mockRejectedValue({ code: "invalidName" });
    expect(await setInboxName("a/b")).toEqual({ code: "invalidName" });
  });
});

describe("noticeText", () => {
  it.each(["restored", "merged", "readOnly", "writeFailed", "inboxFailed"] as const)("%s 的文字里带素材库名", (code) => {
    const text = noticeText(code, 1);
    expect(text).toBe(t(`library.notice.${code}`, { name: "参考" }));
    expect(text).toContain("参考");
  });
});

describe("noticeText：清单里没有这个库", () => {
  it.each(["restored", "merged", "readOnly", "writeFailed", "inboxFailed"] as const)("%s 用不带名字的说法，没有空引号", (code) => {
    const text = noticeText(code, 99);
    expect(text).toBe(t(`library.notice.${code}.unnamed`));
    expect(text).not.toContain("“”");
  });
});
