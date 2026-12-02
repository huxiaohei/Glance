import type { FileId } from "../ipc/types";
import { defaultScope } from "../lib/searchQuery";
import { useCatalog } from "../stores/catalog";
import { useLibrary } from "../stores/library";
import { topView, useNav } from "../stores/nav";
import { searchRunning, useSearch } from "../stores/search";
import { useSelection } from "../stores/selection";
import { cancelEyedropper, eyedropperActive } from "./eyedropper";
import { activeView, registerCommands, type Command } from "./commands";
import { applySimilar, clearSearch } from "./searchActions";
import { focusSearchBox } from "./searchFocus";
import { getImageList } from "./useImageList";
import { getSingleEntry } from "./singleSource";

/** 单张视图（含对比篮来源）先回到网格，再聚焦搜索框：网格还藏着时聚焦无效，等下一帧。 */
function focusBox(fromSingle: boolean): void {
  useSearch.getState().openBar();
  if (fromSingle) requestAnimationFrame(focusSearchBox);
  else focusSearchBox();
}

/** 对象：网格里是焦点图（没有焦点取选中的第一张，须在当前列表里），单张视图里是当前图。 */
function similarTarget(): FileId | null {
  if (activeView() === "single") {
    const top = topView();
    return top.kind === "single" ? top.id : null;
  }
  const { focus, ids } = useSelection.getState();
  const list = getImageList().ids;
  if (focus !== null && list.includes(focus)) return focus;
  return list.find((id) => ids.has(id)) ?? null;
}

/** 对一张图查找相似：加相似条件（label 是文件名），范围按默认；单张视图里同时回到网格。 */
export function findSimilarTo(id: FileId): void {
  const name = getSingleEntry(id)?.name ?? useCatalog.getState().entries.get(id)?.name ?? "";
  const scope = defaultScope(useCatalog.getState().root, useLibrary.getState().rootLibs);
  if (activeView() === "single") useNav.getState().reset();
  applySimilar({ id, label: name }, scope);
}

/** 搜索的命令（设计 10.8）。搜索框里的 Esc 由搜索框自己处理。 */
export const searchCommands: Command[] = [
  {
    id: "search.focus",
    title: "cmd.search.focus",
    category: "cmd.cat.search",
    keys: ["Mod+F"],
    views: ["grid", "single"],
    allowInInput: true,
    run: (ctx) => {
      if (ctx.repeat) return;
      // 别的文本输入框（行内重命名等）有焦点时不抢：重命名框失焦会提交
      const a = document.activeElement as HTMLElement | null;
      if (a && !a.closest("[data-search-box]") && (/^(INPUT|TEXTAREA|SELECT)$/.test(a.tagName) || a.isContentEditable)) return;
      const fromSingle = activeView() === "single";
      if (fromSingle) useNav.getState().reset();
      focusBox(fromSingle);
    },
  },
  {
    id: "search.similar",
    title: "cmd.search.similar",
    category: "cmd.cat.search",
    keys: ["Mod+Shift+F"],
    views: ["grid", "single"],
    run: (ctx) => {
      if (ctx.repeat) return;
      const id = similarTarget();
      if (id !== null) findSimilarTo(id);
    },
  },
  {
    // Esc 先退出吸管；select.clear 与 search.clear 的 when 在吸管中为假，与注册先后无关
    id: "search.eyedropperCancel",
    title: "cmd.search.eyedropperCancel",
    category: "cmd.cat.search",
    keys: ["Escape"],
    views: ["grid"],
    when: eyedropperActive,
    run: (ctx) => {
      if (!ctx.repeat) cancelEyedropper();
    },
  },
  {
    // 排在 select.clear 之后判断：select.clear 在有选中时才抢到 Esc，没有选中时轮到这里
    id: "search.clear",
    title: "cmd.search.clear",
    category: "cmd.cat.search",
    keys: ["Escape"],
    views: ["grid"],
    when: () => !eyedropperActive() && useSelection.getState().ids.size === 0 && searchRunning(),
    run: (ctx) => {
      if (!ctx.repeat) void clearSearch();
    },
  },
];

/** 应用启动时注册一次；返回注销函数。 */
export function registerSearchCommands(): () => void {
  return registerCommands(searchCommands);
}
