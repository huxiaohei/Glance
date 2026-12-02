import { afterEach, describe, expect, it, vi } from "vitest";
import { allCommands, findCommand } from "./commands";
import { fileCommands, registerFileCommands } from "./fileCommands";
import { startRename } from "../stores/rename";
import { useCatalog } from "../stores/catalog";
import { useNav } from "../stores/nav";
import { pasteClipboard } from "./paste";
import { useEditUi } from "../stores/editUi";
import { copyImage, copyPaths, pickAndTransfer, revealFirst, transferToNewChild, trashTargets, undoLast } from "./fileOps";

vi.mock("./fileOps", () => ({
  trashTargets: vi.fn(),
  undoLast: vi.fn(),
  pickAndTransfer: vi.fn(),
  transferToNewChild: vi.fn(),
  copyImage: vi.fn(),
  copyPaths: vi.fn(),
  revealFirst: vi.fn(),
}));
vi.mock("./paste", async (orig) => ({ ...(await orig<typeof import("./paste")>()), pasteClipboard: vi.fn() }));
vi.mock("../stores/rename", () => ({ startRename: vi.fn() }));

const key = (k: string, mods: Partial<KeyboardEvent> = {}) =>
  ({ key: k, metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...mods }) as KeyboardEvent;

let off: (() => void) | null = null;
afterEach(() => {
  useNav.getState().reset();
  useCatalog.getState().reset();
  off?.();
  off = null;
  vi.clearAllMocks();
  vi.unstubAllGlobals();
});

/** 页面上选中的文字 */
const selectText = (text: string) => vi.stubGlobal("window", { getSelection: () => ({ toString: () => text }) });

describe("file commands", () => {
  it("file.trash 在 macOS 上绑定 Mod+Backspace，在其他平台绑定 Delete", () => {
    const mac = fileCommands(true).find((c) => c.id === "file.trash")!;
    const other = fileCommands(false).find((c) => c.id === "file.trash")!;
    expect(mac.keys).toEqual(["Mod+Backspace", "Mod+Delete"]);
    expect(other.keys).toEqual(["Delete"]);
    expect(mac.views).toEqual(["grid", "single"]);
  });

  it("file.trash 调用 trashTargets，忽略自动重复", () => {
    off = registerFileCommands(true);
    const cmd = findCommand(key("Backspace", { metaKey: true }), "grid", false, true);
    expect(cmd?.id).toBe("file.trash");
    cmd!.run({ shift: false, repeat: true });
    expect(trashTargets).not.toHaveBeenCalled();
    cmd!.run({ shift: false, repeat: false });
    expect(trashTargets).toHaveBeenCalledTimes(1);
  });

  it("file.undo 用于所有视图，调用 undoLast，忽略自动重复", () => {
    off = registerFileCommands(false);
    const cmd = findCommand(key("z", { ctrlKey: true }), "single", false, false);
    expect(cmd?.id).toBe("file.undo");
    expect(allCommands().find((c) => c.id === "file.undo")?.views).toBe("all");
    cmd!.run({ shift: false, repeat: true });
    expect(undoLast).not.toHaveBeenCalled();
    cmd!.run({ shift: false, repeat: false });
    expect(undoLast).toHaveBeenCalledTimes(1);
  });

  it("file.undo 在输入框聚焦时不触发", () => {
    off = registerFileCommands(true);
    expect(findCommand(key("z", { metaKey: true }), "grid", true, true)).toBeNull();
    expect(findCommand(key("z", { metaKey: true }), "grid", false, true)?.id).toBe("file.undo");
  });

  it("file.rename 用 F2，用于网格与单张视图，调用 startRename，输入框聚焦时不触发", () => {
    off = registerFileCommands(true);
    expect(findCommand(key("F2"), "single", false, true)?.id).toBe("file.rename");
    expect(findCommand(key("F2"), "grid", true, true)).toBeNull();
    const cmd = findCommand(key("F2"), "grid", false, true)!;
    expect(cmd.views).toEqual(["grid", "single"]);
    cmd.run({ shift: false, repeat: false });
    expect(startRename).toHaveBeenCalledWith();
  });

  it("移动与复制命令没有快捷键，分别调用 pickAndTransfer 与 transferToNewChild", () => {
    const cmds = fileCommands(true);
    const ctx = { repeat: false } as never;
    for (const id of ["file.moveTo", "file.copyTo", "file.moveToNew"]) expect(cmds.find((c) => c.id === id)!.keys).toEqual([]);
    cmds.find((c) => c.id === "file.moveTo")!.run(ctx);
    cmds.find((c) => c.id === "file.copyTo")!.run(ctx);
    cmds.find((c) => c.id === "file.moveToNew")!.run(ctx);
    expect(pickAndTransfer).toHaveBeenNthCalledWith(1, "move");
    expect(pickAndTransfer).toHaveBeenNthCalledWith(2, "copy");
    expect(transferToNewChild).toHaveBeenCalledWith("move");
  });

  it("Mod+C 复制图片、Mod+Shift+C 复制路径，用于网格与单张视图", () => {
    selectText("");
    off = registerFileCommands(true);
    const img = findCommand(key("c", { metaKey: true }), "single", false, true);
    expect(img?.id).toBe("file.copyImage");
    expect(img?.views).toEqual(["grid", "single", "compare"]);
    img!.run({ shift: false, repeat: false });
    expect(copyImage).toHaveBeenCalledTimes(1);
    const paths = findCommand(key("C", { metaKey: true, shiftKey: true }), "grid", false, true);
    expect(paths?.id).toBe("file.copyPath");
    paths!.run({ shift: true, repeat: false });
    expect(copyPaths).toHaveBeenCalledTimes(1);
  });

  it("对比视图里只有复制图片、复制路径、在访达中显示三项文件命令", () => {
    const inCompare = fileCommands(true).filter((c) => c.views === "all" || c.views.includes("compare")).map((c) => c.id);
    expect(inCompare).toEqual(["file.copyImage", "file.copyPath", "file.reveal", "file.undo"]);
    off = registerFileCommands(true);
    expect(findCommand(key("Backspace", { metaKey: true }), "compare", false, true)).toBeNull();
  });

  it("有选中文字时 Mod+C 不匹配 file.copyImage", () => {
    selectText("1920 × 1080");
    off = registerFileCommands(true);
    expect(findCommand(key("c", { metaKey: true }), "single", false, true)).toBeNull();
    expect(findCommand(key("C", { metaKey: true, shiftKey: true }), "single", false, true)).toBeNull();
  });

  it("file.reveal 没有快捷键，标题按平台，调用 revealFirst", () => {
    const mac = fileCommands(true).find((c) => c.id === "file.reveal")!;
    const win = fileCommands(false).find((c) => c.id === "file.reveal")!;
    expect(mac.keys).toEqual([]);
    expect(mac.title).toBe("cmd.file.revealMac");
    expect(win.title).toBe("cmd.file.revealWin");
    mac.run({ shift: false, repeat: false });
    expect(revealFirst).toHaveBeenCalledTimes(1);
  });

  it("basket 来源的单张视图里改文件的命令都不匹配；复制图片与路径保留", () => {
    selectText("");
    off = registerFileCommands(true);
    useCatalog.setState({ root: { path: "/r" } as never });
    useNav.getState().openCompare();
    useNav.getState().openSingle(1, "basket");
    expect(findCommand(key("F2"), "single", false, true)).toBeNull();
    expect(findCommand(key("Backspace", { metaKey: true }), "single", false, true)).toBeNull();
    expect(findCommand(key("z", { metaKey: true }), "single", false, true)).toBeNull();
    for (const id of ["file.moveTo", "file.copyTo", "file.moveToNew"]) {
      expect(allCommands().find((c) => c.id === id)!.when!()).toBe(false);
    }
    expect(findCommand(key("c", { metaKey: true }), "single", false, true)?.id).toBe("file.copyImage");
    expect(findCommand(key("C", { metaKey: true, shiftKey: true }), "single", false, true)?.id).toBe("file.copyPath");
  });

  it("对比视图里 Mod+Z 不响应", () => {
    off = registerFileCommands(true);
    useCatalog.setState({ root: { path: "/r" } as never });
    useNav.getState().openCompare();
    expect(findCommand(key("z", { metaKey: true }), "compare", false, true)).toBeNull();
    useNav.getState().back();
    expect(findCommand(key("z", { metaKey: true }), "grid", false, true)?.id).toBe("file.undo");
  });

  describe("file.paste", () => {
    const openRoot = () => {
      const c = useCatalog.getState();
      c.begin({ generation: 1, kind: "folder", path: "/r", name: "r", recursive: true, focus: null });
      c.apply({ type: "batch", generation: 1, entries: [{ id: 42, relPath: "x.png", size: 1, mtimeMs: 1 }] });
    };
    const find = (view: "start" | "grid" | "single" | "compare" | "edit", inInput = false) =>
      findCommand(key("v", { metaKey: true }), view, inInput, true);

    it("绑定 Mod+V，不标 allowInInput，视图为 start / grid / single", () => {
      const c = fileCommands(true).find((x) => x.id === "file.paste")!;
      expect(c.keys).toEqual(["Mod+V"]);
      expect(c.views).toEqual(["start", "grid", "single"]);
      expect(c.allowInInput).toBeUndefined();
    });
    it("启动页、网格、folder 来源的单张里命中，调用 pasteClipboard，忽略自动重复", () => {
      off = registerFileCommands(true);
      expect(find("start")?.id).toBe("file.paste");
      openRoot();
      expect(find("grid")?.id).toBe("file.paste");
      useNav.getState().openSingle(42, "folder");
      const cmd = find("single")!;
      expect(cmd.id).toBe("file.paste");
      cmd.run({ shift: false, repeat: true });
      expect(pasteClipboard).not.toHaveBeenCalled();
      cmd.run({ shift: false, repeat: false });
      expect(pasteClipboard).toHaveBeenCalledTimes(1);
    });
    it("basket / selection 来源的单张里不命中", () => {
      off = registerFileCommands(true);
      openRoot();
      useNav.getState().openSingle(42, "basket");
      expect(find("single")).toBeNull();
      useNav.getState().openSingle(42, "selection");
      expect(find("single")).toBeNull();
    });
    it("对比与编辑视图里不命中", () => {
      off = registerFileCommands(true);
      openRoot();
      expect(find("compare")).toBeNull();
      expect(find("edit")).toBeNull();
    });
    it("输入控件聚焦时不命中", () => {
      off = registerFileCommands(true);
      openRoot();
      expect(find("grid", true)).toBeNull();
    });
    afterEach(() => useEditUi.setState({ status: "idle", batch: null }));
  });
});
