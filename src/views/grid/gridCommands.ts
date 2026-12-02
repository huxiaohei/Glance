import { enterBatch } from "../../app/batchMode";
import { registerCommands, type Command, type CommandCtx } from "../../app/commands";
import { eyedropperActive } from "../../app/eyedropper";
import { opTargets } from "../../app/fileOps";
import { moveInLayout, type Move } from "../../lib/gridLayout";
import { moveTo, selectAll } from "../../lib/selection";
import { useBatch } from "../../stores/batch";
import { useGridCtx } from "../../stores/gridCtx";
import { useNav } from "../../stores/nav";
import { searchRunning } from "../../stores/search";
import { useSelection } from "../../stores/selection";
import { unavailableTip } from "../../lib/unavailableTip";
import { allUnavailable, useThumbs } from "../../stores/thumbs";
import { showToast } from "../../stores/toast";
import type { EditTab, FileId } from "../../ipc/types";
import { enterEdit } from "../edit/editCommands";

/** 没有焦点（或焦点不在当前布局里）时落到第一张；否则按布局移动。extend 时从锚点扩展选中。 */
function navigate(move: Move, ctx: CommandCtx): void {
  const { list, layout, reveal } = useGridCtx.getState();
  if (list.ids.length === 0) return;
  const sel = useSelection.getState();
  const moved = sel.focus === null ? null : moveInLayout(layout, list, sel.focus, move);
  const target = moved ?? list.ids[0];
  sel.set(moveTo(sel, list, target, ctx.shift));
  reveal(target);
}

const navCommand = (move: Move, key: string): Command => ({
  id: `nav.${move}`,
  title: `cmd.nav.${move}` as const,
  category: "cmd.cat.nav",
  keys: [key, `Shift+${key}`],
  views: ["grid"],
  run: (ctx) => navigate(move, ctx),
});

/** 批量入口（工具栏、状态栏、右键菜单）的处理对象：有选中时是选中的图，没有选中时是当前列表里的全部图片
 *  （折叠的分组不算）。E 键不走这里，没有选中时不做事。 */
export function batchTargets(): FileId[] {
  if (useSelection.getState().ids.size > 0) return opTargets();
  return [...useGridCtx.getState().list.ids];
}

/** 对象 ≥ 2 张：批量（进行中不做事）；1 张：单张编辑（tab 为空时用上次的页签）。
 *  操作对象全都不能显示（缺系统解码组件或没有预览图）时不进入，给提示条。 */
function startEdit(tab: EditTab | undefined, targets: FileId[] = opTargets()): void {
  const { unavailable } = useThumbs.getState();
  if (allUnavailable(unavailable, targets)) {
    showToast({ text: unavailableTip(unavailable, targets) });
    return;
  }
  if (targets.length >= 2) {
    if (useBatch.getState().progress !== null) return;
    const { focus } = useSelection.getState();
    void enterBatch(targets, focus ?? targets[0], tab === "convert" ? "convert" : "compress");
    return;
  }
  if (targets.length !== 1) return;
  useNav.getState().openSingle(targets[0], "folder");
  void enterEdit(targets[0], tab);
}

const gridCommands: Command[] = [
  navCommand("left", "ArrowLeft"),
  navCommand("right", "ArrowRight"),
  navCommand("up", "ArrowUp"),
  navCommand("down", "ArrowDown"),
  navCommand("home", "Home"),
  navCommand("end", "End"),
  {
    id: "select.all",
    title: "cmd.select.all",
    category: "cmd.cat.select",
    keys: ["Mod+A"],
    views: ["grid"],
    run: () => {
      const sel = useSelection.getState();
      sel.set(selectAll(sel, useGridCtx.getState().list));
    },
  },
  {
    id: "select.clear",
    title: "cmd.select.clear",
    category: "cmd.cat.select",
    keys: ["Escape"],
    views: ["grid"],
    // 没有选中而搜索进行中时，Esc 留给 search.clear（先取消选中，再清除搜索）
    when: () => !eyedropperActive() && (useSelection.getState().ids.size > 0 || !searchRunning()),
    run: ({ repeat }) => {
      if (!repeat) useSelection.getState().clear();
    },
  },
  {
    id: "grid.open",
    title: "cmd.grid.open",
    category: "cmd.cat.view",
    keys: ["Enter"],
    views: ["grid"],
    run: () => {
      // 焦点为空、或所在分组已折叠（不在列表里）时不做事
      const { focus } = useSelection.getState();
      if (focus === null || !useGridCtx.getState().list.ids.includes(focus)) return;
      useNav.getState().openSingle(focus);
    },
  },
  {
    // E 键与右键菜单：多张等同批量压缩；一张先切到单张视图并定位这张图，再进入编辑
    id: "grid.edit",
    title: "cmd.grid.edit",
    category: "cmd.cat.edit",
    keys: ["E"],
    views: ["grid"],
    run: ({ repeat }) => {
      if (repeat) return;
      startEdit(undefined);
    },
  },
  {
    id: "grid.batchCompress",
    title: "cmd.grid.batchCompress",
    category: "cmd.cat.edit",
    keys: [],
    views: ["grid"],
    run: () => startEdit("compress", batchTargets()),
  },
  {
    id: "grid.batchConvert",
    title: "cmd.grid.batchConvert",
    category: "cmd.cat.edit",
    keys: [],
    views: ["grid"],
    run: () => startEdit("convert", batchTargets()),
  },
];

/** GridView 挂载期间注册；返回注销函数。 */
export function registerGridCommands(): () => void {
  return registerCommands(gridCommands);
}
