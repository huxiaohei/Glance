import type { FileId } from "../ipc/types";
import { useSelection } from "../stores/selection";
import { useSingleUi } from "../stores/singleUi";
import { useTagEditor } from "../stores/tagEditor";
import { inLibrary, setRating, showNotLibrary } from "./annotActions";
import { activeView, registerCommands, type Command } from "./commands";
import { opTargets } from "./fileOps";

/** 弹层的参考点：焦点格（在对象里时）否则第一张的格子下沿；找不到格子时放在窗口中间偏上。 */
function anchorFor(ids: FileId[]): { x: number; y: number } {
  const { focus } = useSelection.getState();
  const id = focus !== null && ids.includes(focus) ? focus : ids[0];
  if (typeof document === "undefined") return { x: 0, y: 0 };
  const cell = document.querySelector<HTMLElement>(`.thumb-cell[data-id="${id}"]`);
  if (cell) {
    const r = cell.getBoundingClientRect();
    return { x: r.left, y: r.bottom + 4 };
  }
  return { x: window.innerWidth / 2 - 130, y: window.innerHeight / 3 };
}

/** T：网格里在选中图附近打开加标签弹层；单张视图里打开详情面板并聚焦“添加标签”。都不在素材库时只给提示。 */
export function openTagging(): void {
  const ids = opTargets();
  if (ids.length === 0) return;
  if (!ids.some(inLibrary)) {
    showNotLibrary();
    return;
  }
  if (activeView() === "single") useSingleUi.getState().focusTags();
  else useTagEditor.getState().show(ids, anchorFor(ids));
}

function rate(rating: number | null): void {
  const ids = opTargets();
  if (ids.length > 0) void setRating(ids, rating);
}

const rateCommand = (n: 1 | 2 | 3 | 4 | 5): Command => ({
  id: `annot.rate${n}`,
  title: `cmd.annot.rate${n}` as const,
  category: "cmd.cat.annot",
  keys: [`Mod+${n}`],
  views: ["grid", "single"],
  run: (ctx) => {
    if (!ctx.repeat) rate(n);
  },
});

/** 标注的命令（设计 12.9）：T 加标签，Mod+1…5 设星级，Mod+0 清除。作用于选中的图（网格）或当前图（单张），没有对象时不做事。 */
export const annotCommands: Command[] = [
  {
    id: "annot.tag",
    title: "cmd.annot.tag",
    category: "cmd.cat.annot",
    keys: ["T"],
    views: ["grid", "single"],
    when: () => useTagEditor.getState().open === null,
    run: (ctx) => {
      if (!ctx.repeat) openTagging();
    },
  },
  rateCommand(1),
  rateCommand(2),
  rateCommand(3),
  rateCommand(4),
  rateCommand(5),
  {
    id: "annot.rateClear",
    title: "cmd.annot.rateClear",
    category: "cmd.cat.annot",
    keys: ["Mod+0"],
    views: ["grid", "single"],
    run: (ctx) => {
      if (!ctx.repeat) rate(null);
    },
  },
];

/** 应用启动时注册一次；返回注销函数。 */
export function registerAnnotCommands(): () => void {
  return registerCommands(annotCommands);
}
