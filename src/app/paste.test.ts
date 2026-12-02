import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { setLanguage } from "../i18n";
import { paste, pasteOpen } from "../ipc/api";
import type { PasteReport } from "../ipc/types";
import { useCatalog } from "../stores/catalog";
import { useEditUi } from "../stores/editUi";
import { useListView } from "../stores/listView";
import { useNav } from "../stores/nav";
import { useSettings } from "../stores/settings";
import { useToast } from "../stores/toast";
import { canPaste, onPasted, pasteClipboard, pasteToast } from "./paste";

vi.mock("../ipc/api", () => ({
  paste: vi.fn(),
  pasteOpen: vi.fn(),
  fsRename: vi.fn(),
  fsTrash: vi.fn(),
  fsUndo: vi.fn(),
  fsMove: vi.fn(),
  fsCopy: vi.fn(),
  clipboardCopyImage: vi.fn(),
  clipboardCopyPaths: vi.fn(),
  reveal: vi.fn(),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn() }));
vi.mock("../views/common/NamePrompt", () => ({ askName: vi.fn() }));

const rep = (r: Partial<PasteReport>): PasteReport => ({
  source: "image", ids: [], ignored: 0, failed: [], token: null, outside: false, ...r,
});
const noop = { undo: vi.fn<(token: number) => void>(), elsewhere: vi.fn() };
const toast = () => useToast.getState().current;

beforeEach(() => {
  setLanguage("zh-CN");
  useCatalog.getState().reset();
  useNav.getState().reset();
  useListView.getState().resetForNewRoot(true);
  useToast.setState({ current: null });
  useSettings.setState({ open: false });
  useEditUi.setState({ status: "idle", batch: null });
  onPasted(() => {});
  vi.mocked(paste).mockReset();
  vi.mocked(pasteOpen).mockReset();
  vi.mocked(openDialog).mockReset();
  noop.undo.mockReset();
  noop.elsewhere.mockReset();
});
afterEach(() => setLanguage("zh-CN"));

const openRoot = () => {
  const c = useCatalog.getState();
  c.begin({ generation: 1, kind: "folder", path: "/r", name: "r", recursive: true, focus: null });
  c.apply({ type: "batch", generation: 1, entries: [{ id: 42, relPath: "a/x.png", size: 1, mtimeMs: 1 }] });
};

interface Row {
  name: string;
  r: { ok: PasteReport } | { err: string };
  zh: string;
  en: string;
  actions: string[]; // 中文标签
  actionsEn: string[];
  details?: string;
}
const UNDO = ["撤销"], UNDO_EN = ["Undo"], ELSE = ["另存到其他位置…"], ELSE_EN = ["Save to Another Location…"];
const rows: Row[] = [
  { name: "none", r: { ok: rep({ source: "none" }) }, zh: "剪贴板里没有图片", en: "No image on the clipboard", actions: [], actionsEn: [] },
  { name: "none+ignored", r: { ok: rep({ source: "none", ignored: 2 }) }, zh: "剪贴板里没有图片，忽略了 2 项", en: "No image on the clipboard, ignored 2 items", actions: [], actionsEn: [] },
  { name: "one", r: { ok: rep({ ids: [1], token: 7 }) }, zh: "已粘贴 1 张图片", en: "Pasted 1 image", actions: UNDO, actionsEn: UNDO_EN },
  { name: "three+ignored", r: { ok: rep({ ids: [1, 2, 3], token: 7, ignored: 1 }) }, zh: "已粘贴 3 张图片，忽略了 1 项", en: "Pasted 3 images, ignored 1 item", actions: UNDO, actionsEn: UNDO_EN },
  { name: "partial", r: { ok: rep({ ids: [1, 2], token: 7, failed: [{ name: "x.png", code: "denied" }] }) }, zh: "已粘贴 2 张图片", en: "Pasted 2 images", actions: UNDO, actionsEn: UNDO_EN, details: "x.png" },
  { name: "allfail denied", r: { ok: rep({ failed: [{ name: "x.png", code: "denied" }], ignored: 1 }) }, zh: "没有权限", en: "Permission denied", actions: ELSE, actionsEn: ELSE_EN },
  { name: "allfail notFound", r: { ok: rep({ failed: [{ name: "x.png", code: "notFound" }] }) }, zh: "文件不存在", en: "File not found", actions: [], actionsEn: [] },
  { name: "tooLarge", r: { err: "tooLarge" }, zh: "图片过大，无法粘贴", en: "The image is too large to paste", actions: [], actionsEn: [] },
  { name: "readOnly", r: { err: "readOnly" }, zh: "目录或磁盘是只读的", en: "The folder or disk is read-only", actions: ELSE, actionsEn: ELSE_EN },
  { name: "diskFull", r: { err: "diskFull" }, zh: "磁盘已满", en: "The disk is full", actions: ELSE, actionsEn: ELSE_EN },
  { name: "err denied", r: { err: "denied" }, zh: "没有权限", en: "Permission denied", actions: ELSE, actionsEn: ELSE_EN },
  { name: "err other", r: { err: "other" }, zh: "操作失败", en: "The operation failed", actions: [], actionsEn: [] },
];

describe("pasteToast", () => {
  for (const row of rows) {
    it(`${row.name}：中文`, () => {
      setLanguage("zh-CN");
      const s = pasteToast(row.r, noop);
      expect(s.text).toBe(row.zh);
      expect((s.actions ?? []).map((a) => a.label)).toEqual(row.actions);
      if (row.details) expect(s.details?.join("\n")).toContain(row.details);
      else expect(s.details).toBeUndefined();
    });
    it(`${row.name}：English`, () => {
      setLanguage("en");
      const s = pasteToast(row.r, noop);
      expect(s.text).toBe(row.en);
      expect((s.actions ?? []).map((a) => a.label)).toEqual(row.actionsEn);
    });
  }
  it("动作接到传入的处理函数", () => {
    pasteToast({ ok: rep({ ids: [1], token: 7 }) }, noop).actions![0].run();
    expect(noop.undo).toHaveBeenCalledWith(7);
    pasteToast({ err: "denied" }, noop).actions![0].run();
    expect(noop.elsewhere).toHaveBeenCalledTimes(1);
  });
});

describe("canPaste", () => {
  it("没有根目录（启动页）为真", () => expect(canPaste()).toBe(true));
  it("grid 为真", () => {
    openRoot();
    expect(canPaste()).toBe(true);
  });
  it("single 来源 folder 为真，basket / selection 为假", () => {
    openRoot();
    useNav.getState().openSingle(42, "folder");
    expect(canPaste()).toBe(true);
    useNav.getState().openSingle(42, "basket");
    expect(canPaste()).toBe(false);
    useNav.getState().openSingle(42, "selection");
    expect(canPaste()).toBe(false);
  });
  it("compare 为假", () => {
    openRoot();
    useNav.getState().openCompare();
    expect(canPaste()).toBe(false);
  });
  it("编辑中为假", () => {
    openRoot();
    useNav.getState().openSingle(42, "folder");
    useEditUi.setState({ status: "ready" } as never);
    expect(canPaste()).toBe(false);
  });
  it("设置对话框打开时为假", () => {
    openRoot();
    useSettings.setState({ open: true });
    expect(canPaste()).toBe(false);
  });
});

describe("pasteClipboard", () => {
  it("网格：dirFilter 为 null → dir 空串；第二参数是时间戳", async () => {
    openRoot();
    vi.mocked(paste).mockResolvedValue(rep({ source: "none" }));
    await pasteClipboard();
    expect(paste).toHaveBeenCalledWith({ kind: "dir", dir: "" }, expect.stringMatching(/^\d{8}_\d{6}$/));
  });
  it("网格：dirFilter 为 a/b", async () => {
    openRoot();
    useListView.getState().setDirFilter("a/b");
    vi.mocked(paste).mockResolvedValue(rep({ source: "none" }));
    await pasteClipboard();
    expect(vi.mocked(paste).mock.calls[0][0]).toEqual({ kind: "dir", dir: "a/b" });
  });
  it("单张 folder 来源：beside 当前图", async () => {
    openRoot();
    useNav.getState().openSingle(42, "folder");
    vi.mocked(paste).mockResolvedValue(rep({ source: "none" }));
    await pasteClipboard();
    expect(vi.mocked(paste).mock.calls[0][0]).toEqual({ kind: "beside", id: 42 });
  });
  it("拒绝为 tooLarge → 提示“图片过大，无法粘贴”", async () => {
    openRoot();
    vi.mocked(paste).mockRejectedValue("tooLarge");
    await pasteClipboard();
    expect(toast()?.text).toBe("图片过大，无法粘贴");
  });
  it("成功且不在外部 → onPasted 以 (ids, grid) 调用", async () => {
    openRoot();
    const fn = vi.fn();
    onPasted(fn);
    vi.mocked(paste).mockResolvedValue(rep({ ids: [5, 6], token: 1 }));
    await pasteClipboard();
    expect(fn).toHaveBeenCalledWith([5, 6], "grid");
    expect(toast()?.text).toBe("已粘贴 2 张图片");
  });
  it("单张视图 → onPasted 的视图是 single", async () => {
    openRoot();
    useNav.getState().openSingle(42, "folder");
    const fn = vi.fn();
    onPasted(fn);
    vi.mocked(paste).mockResolvedValue(rep({ ids: [5], token: 1 }));
    await pasteClipboard();
    expect(fn).toHaveBeenCalledWith([5], "single");
  });
  it("outside 为真 → 不调 onPasted", async () => {
    openRoot();
    const fn = vi.fn();
    onPasted(fn);
    vi.mocked(paste).mockResolvedValue(rep({ ids: [5], token: 1, outside: true }));
    await pasteClipboard();
    expect(fn).not.toHaveBeenCalled();
  });
  it("没有新图时不调 onPasted", async () => {
    openRoot();
    const fn = vi.fn();
    onPasted(fn);
    vi.mocked(paste).mockResolvedValue(rep({ source: "none" }));
    await pasteClipboard();
    expect(fn).not.toHaveBeenCalled();
  });
  it("“另存到其他位置…”：选了目录就以 path 再粘贴一次", async () => {
    openRoot();
    vi.mocked(paste).mockRejectedValueOnce("denied").mockResolvedValueOnce(rep({ ids: [9], token: 2, outside: true }));
    await pasteClipboard();
    vi.mocked(openDialog).mockResolvedValue("/tmp/x");
    toast()!.actions![0].run();
    await vi.waitFor(() => expect(paste).toHaveBeenCalledTimes(2));
    expect(vi.mocked(paste).mock.calls[1][0]).toEqual({ kind: "path", path: "/tmp/x" });
    expect(vi.mocked(paste).mock.calls[1][1]).toMatch(/^\d{8}_\d{6}$/);
    await vi.waitFor(() => expect(toast()?.text).toBe("已粘贴 1 张图片"));
  });
  it("“另存到其他位置…”：取消对话框不再粘贴", async () => {
    openRoot();
    vi.mocked(paste).mockRejectedValueOnce("denied");
    await pasteClipboard();
    vi.mocked(openDialog).mockResolvedValue(null);
    toast()!.actions![0].run();
    await vi.waitFor(() => expect(openDialog).toHaveBeenCalled());
    await new Promise((r) => setTimeout(r, 0));
    expect(paste).toHaveBeenCalledTimes(1);
  });
  it("启动页：opened 不提示", async () => {
    vi.mocked(pasteOpen).mockResolvedValue("opened");
    await pasteClipboard();
    expect(toast()).toBeNull();
    expect(paste).not.toHaveBeenCalled();
  });
  it("启动页：image → 先打开一个文件夹，再粘贴", async () => {
    vi.mocked(pasteOpen).mockResolvedValue("image");
    await pasteClipboard();
    expect(toast()?.text).toBe("先打开一个文件夹，再粘贴");
    expect(paste).not.toHaveBeenCalled();
  });
  it("启动页：none → 剪贴板里没有图片", async () => {
    vi.mocked(pasteOpen).mockResolvedValue("none");
    await pasteClipboard();
    expect(toast()?.text).toBe("剪贴板里没有图片");
  });
  it("启动页英文", async () => {
    setLanguage("en");
    vi.mocked(pasteOpen).mockResolvedValue("image");
    await pasteClipboard();
    expect(toast()?.text).toBe("Open a folder first, then paste");
  });
});
