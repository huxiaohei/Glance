import { activeView, registerCommands, type Command } from "./commands";
import { singleSource } from "./singleSource";
import { canPaste, pasteClipboard } from "./paste";
import { copyImage, copyPaths, pickAndTransfer, revealFirst, transferToNewChild, trashTargets, undoLast } from "./fileOps";
import { startRename } from "../stores/rename";
import { startNewDir } from "../stores/dirEdit";
import { useCatalog } from "../stores/catalog";
import { isSearchRoot } from "../lib/rootKind";
import { IS_MAC } from "./keys";

/** 页面上没有选中的文字：有的话 Mod+C 留给系统复制文字（例如详情面板里的文字）。 */
function noTextSelected(): boolean {
  return (window.getSelection()?.toString() ?? "") === "";
}

/** 会改文件的命令只在目录来源下可用：对比篮来源的单张视图里不提供（设计 §4.4）。 */
const notBasket = () => singleSource() !== "basket";

/** 文件操作的命令。删除键按平台习惯：macOS 用 ⌘⌫（⌘⌦ 同样可用），其他平台用 Delete。 */
export function fileCommands(isMac: boolean): Command[] {
  return [
    {
      id: "file.trash",
      title: "cmd.file.trash",
      category: "cmd.cat.file",
      keys: isMac ? ["Mod+Backspace", "Mod+Delete"] : ["Delete"],
      views: ["grid", "single"],
      when: notBasket,
      run: (ctx) => {
        if (!ctx.repeat) void trashTargets();
      },
    },
    {
      id: "file.rename",
      title: "cmd.file.rename",
      category: "cmd.cat.file",
      keys: ["F2"],
      views: ["grid", "single"],
      when: notBasket,
      run: () => startRename(),
    },
    {
      id: "dir.new",
      title: "cmd.dir.new",
      category: "cmd.cat.file",
      // 永远只新建空文件夹，有选中的图也不带它们进去
      keys: ["Mod+Shift+N"],
      views: ["grid"],
      when: () => {
        const root = useCatalog.getState().root;
        return root !== null && !isSearchRoot(root);
      },
      run: (ctx) => {
        if (!ctx.repeat) startNewDir();
      },
    },
    {
      id: "file.moveTo",
      title: "cmd.file.moveTo",
      category: "cmd.cat.file",
      keys: [],
      views: ["grid", "single"],
      when: notBasket,
      run: (ctx) => {
        if (!ctx.repeat) void pickAndTransfer("move");
      },
    },
    {
      id: "file.copyTo",
      title: "cmd.file.copyTo",
      category: "cmd.cat.file",
      keys: [],
      views: ["grid", "single"],
      when: notBasket,
      run: (ctx) => {
        if (!ctx.repeat) void pickAndTransfer("copy");
      },
    },
    {
      id: "file.moveToNew",
      title: "cmd.file.moveToNew",
      category: "cmd.cat.file",
      keys: [],
      views: ["grid", "single"],
      when: notBasket,
      run: (ctx) => {
        if (!ctx.repeat) void transferToNewChild("move");
      },
    },
    {
      id: "file.copyImage",
      title: "cmd.file.copyImage",
      category: "cmd.cat.file",
      keys: ["Mod+C"],
      views: ["grid", "single", "compare"],
      when: noTextSelected,
      run: (ctx) => {
        if (!ctx.repeat) void copyImage();
      },
    },
    {
      id: "file.copyPath",
      title: "cmd.file.copyPath",
      category: "cmd.cat.file",
      keys: ["Mod+Shift+C"],
      views: ["grid", "single", "compare"],
      when: noTextSelected,
      run: (ctx) => {
        if (!ctx.repeat) void copyPaths();
      },
    },
    {
      id: "file.reveal",
      title: isMac ? "cmd.file.revealMac" : "cmd.file.revealWin",
      category: "cmd.cat.file",
      keys: [],
      views: ["grid", "single", "compare"],
      run: (ctx) => {
        if (!ctx.repeat) void revealFirst();
      },
    },
    {
      id: "file.paste",
      title: "cmd.file.paste",
      category: "cmd.cat.file",
      keys: ["Mod+V"],
      // 不标 allowInInput：输入框聚焦时是系统的文字粘贴
      views: ["start", "grid", "single"],
      when: canPaste,
      run: (ctx) => {
        if (!ctx.repeat) void pasteClipboard();
      },
    },
    {
      id: "file.undo",
      title: "cmd.file.undo",
      category: "cmd.cat.file",
      keys: ["Mod+Z"],
      // 不标 allowInInput：输入框里的 Mod+Z 留给文字撤销
      views: "all",
      // 对比篮来源的单张与对比视图里没有文件操作，Mod+Z 不响应（设计 §4.5）；编辑中不改文件，也不响应
      when: () => notBasket() && activeView() !== "compare" && activeView() !== "edit",
      run: (ctx) => {
        if (!ctx.repeat) void undoLast();
      },
    },
  ];
}

/** 应用启动时注册一次；返回注销函数。 */
export function registerFileCommands(isMac: boolean = IS_MAC): () => void {
  return registerCommands(fileCommands(isMac));
}
