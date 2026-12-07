import { t } from "../i18n";
import { fsRecentTargets } from "../ipc/api";
import { allNoCompressNames } from "../lib/editAvailability";
import { lastSegment } from "../lib/lastSegment";
import { isSearchRoot } from "../lib/rootKind";
import { useAnimated } from "../stores/animated";
import { useBasket } from "../stores/basket";
import { useCatalog } from "../stores/catalog";
import { useCompareUi } from "../stores/compareUi";
import { batchRunning } from "../stores/batch";
import { topView } from "../stores/nav";
import { allUnavailable, useThumbs } from "../stores/thumbs";
import { activeView, allCommands } from "./commands";
import { opTargets, pickAndTransfer, readTargets, transferTo, transferToNewChild, type TransferKind } from "./fileOps";
import { popup } from "./nativeMenu";
import { canPaste } from "./paste";
import { addLibrary, removeLibrary, setDefaultLibrary } from "./libraryActions";
import { useLibrary } from "../stores/library";
import { openDupDialog } from "../stores/dupDialog";
import type { LibraryInfo, SmartFolder } from "../ipc/types";
import { trashDir } from "./dirOps";
import { dirGuard } from "../lib/dirGuard";
import { startNewDir, startRenameDir } from "../stores/dirEdit";
import { deleteSmart, editSmart, renameSmart } from "./smartActions";
import { singleSource } from "./singleSource";
import { batchTargets } from "../views/grid/gridCommands";

export type MenuNode =
  | { kind: "item"; label: string; accelerator?: string; enabled: boolean; run(): void }
  | { kind: "separator" }
  | { kind: "submenu"; label: string; enabled: boolean; children: MenuNode[] };

/** readOnly：不出改文件的项（重命名、移动到、复制到、删除），用于对比篮来源的单张视图。
 *  compare：对比视图，只有“移出对比”与复制图片 / 路径、在访达中显示（同样不出改文件的项）。
 *  removable：对比视图里焦点格在篮内（缺失也算）：count 为 0（焦点缺失）时仍出四项，只有“移出对比”可用。
 *  edit：编辑模式，只有复制图片 / 路径、在访达中显示（不改文件，也不重新进入编辑）。
 *  animated：唯一的操作对象已知是动图，“编辑”置灰。 */
export interface MenuCtx {
  view: "grid" | "single" | "compare" | "edit";
  count: number;
  recent: string[];
  readOnly?: boolean;
  removable?: boolean;
  animated?: boolean;
  /** 批量任务进行中：批量项置灰。 */
  batchBusy?: boolean;
  /** 操作对象的文件名（与 count 一一对应时才有意义）：全是 HEIC / HEIF / AVIF 时“批量压缩…”置灰。 */
  names?: string[];
  /** 操作对象全都不能显示（缺系统解码组件或没有预览图）：编辑与批量项置灰。 */
  unavailable?: boolean;
}

/** 命令表里的一条命令做成菜单项：标签与快捷键取自命令表，点击即命令的 run。命令未注册时没有这一项。 */
function commandItem(id: string, enabled: boolean): MenuNode[] {
  const cmd = allCommands().find((c) => c.id === id);
  if (!cmd) return [];
  const accelerator = cmd.keys[0];
  return [
    {
      kind: "item",
      label: t(cmd.title),
      ...(accelerator ? { accelerator } : {}),
      enabled,
      run: () => cmd.run({ shift: false, repeat: false }),
    },
  ];
}

function transferSubmenu(kind: TransferKind, recent: string[]): MenuNode {
  const names = recent.map(lastSegment);
  const items: MenuNode[] = recent.map((path, i) => ({
    kind: "item",
    // 末级目录重名时显示完整路径
    label: names.filter((n) => n === names[i]).length > 1 ? path : names[i],
    enabled: true,
    run: () => void transferTo(kind, { kind: "path", path }),
  }));
  if (items.length > 0) items.push({ kind: "separator" });
  items.push({ kind: "item", label: t("menu.pickDir"), enabled: true, run: () => void pickAndTransfer(kind) });
  return { kind: "submenu", label: t(kind === "move" ? "menu.moveTo" : "menu.copyTo"), enabled: true, children: items };
}

/** “设星级 ▸ 1–5 / 清除”：各项取命令表里 annot.rate1…5 与 annot.rateClear 的快捷键与 run。命令未注册时没有这一项。 */
function ratingSubmenu(): MenuNode[] {
  const ids = ["annot.rate1", "annot.rate2", "annot.rate3", "annot.rate4", "annot.rate5", "annot.rateClear"];
  const cmds = allCommands();
  const children: MenuNode[] = [];
  ids.forEach((id, i) => {
    const cmd = cmds.find((c) => c.id === id);
    if (!cmd) return;
    if (id === "annot.rateClear") children.push({ kind: "separator" });
    children.push({
      kind: "item",
      label: id === "annot.rateClear" ? t("menu.rating.clear") : t("menu.rating.n", { n: i + 1 }),
      ...(cmd.keys[0] ? { accelerator: cmd.keys[0] } : {}),
      enabled: true,
      run: () => cmd.run({ shift: false, repeat: false }),
    });
  });
  return children.length > 0 ? [{ kind: "submenu", label: t("menu.rating"), enabled: true, children }] : [];
}

/** 当前视图与操作对象下的菜单。组之间有分隔线；没有操作对象时为空。 */
export function buildImageMenu(ctx: MenuCtx): MenuNode[] {
  const compare = ctx.view === "compare";
  if (ctx.count === 0 && !(compare && ctx.removable)) return [];
  const single = ctx.count === 1;
  const groups: MenuNode[][] = [
    ctx.view === "grid"
      ? [
          ...commandItem("grid.open", single),
          ...(ctx.count >= 2
            ? [
              ...commandItem("grid.batchCompress", !ctx.batchBusy && !ctx.unavailable && !allNoCompressNames(ctx.names ?? [])),
              ...commandItem("grid.batchConvert", !ctx.batchBusy && !ctx.unavailable),
            ]
            : commandItem("grid.edit", single && !ctx.animated && !ctx.unavailable)),
        ]
      : [],
    ctx.view === "single" ? commandItem("edit.open", single && !ctx.animated && !ctx.unavailable) : [],
    compare ? commandItem("compare.remove", true) : [],
    // 标注（网格与单张视图）：加标签与设星级；不在素材库时执行后给提示
    ctx.view === "grid" || ctx.view === "single" ? [...commandItem("annot.tag", ctx.count > 0), ...ratingSubmenu()] : [],
    // 查找相似图：只对一张图
    ctx.view === "grid" || ctx.view === "single" ? commandItem("search.similar", single) : [],
    ctx.readOnly || compare || ctx.view === "edit" ? [] : [
      // 搜索会话的根是虚拟的，没有“当前目录”可在其下新建文件夹
      ...(isSearchRoot(useCatalog.getState().root) ? [] : [
        { kind: "item" as const, label: t("menu.newDirWith", { n: ctx.count }), enabled: true, run: () => void transferToNewChild("move") },
      ]),
      ...commandItem("file.rename", single),
      transferSubmenu("move", ctx.recent),
      transferSubmenu("copy", ctx.recent),
      ...commandItem("file.trash", true),
    ],
    [
      ...commandItem("file.copyImage", single),
      ...commandItem("file.copyPath", ctx.count > 0),
      ...commandItem("file.reveal", single),
    ],
  ];
  const out: MenuNode[] = [];
  for (const g of groups) {
    if (g.length === 0) continue;
    if (out.length > 0) out.push({ kind: "separator" });
    out.push(...g);
  }
  return out;
}

/** 取最近目标后弹出菜单；弹出出错不向外抛。 */
export async function showImageMenu(): Promise<void> {
  const editing = activeView() === "edit";
  const targets = editing ? readTargets() : opTargets();
  const count = targets.length;
  const kind = topView().kind;
  const view = editing ? "edit" : kind === "single" || kind === "compare" ? kind : "grid";
  const animated = count === 1 && useAnimated.getState().ids.has(targets[0]);
  const recent = await fsRecentTargets().catch(() => [] as string[]);
  const focus = useCompareUi.getState().focus;
  const removable = view === "compare" && focus !== null && useBasket.getState().order.includes(focus);
  const names = targets.map((id) => useCatalog.getState().entries.get(id)?.name ?? "");
  const unavailable = allUnavailable(useThumbs.getState().unavailable, targets);
  const nodes = buildImageMenu({
    view, count, recent, names, readOnly: singleSource() === "basket", removable, animated, batchBusy: batchRunning(), unavailable,
  });
  if (nodes.length === 0) return;
  try {
    await popup(nodes);
  } catch {
    // 原生菜单弹不出来时没有可做的补救
  }
}

/** 网格空白处的菜单：“粘贴”（是否可用与快捷键一致，canPaste），网格里另有批量压缩 / 批量转格式。 */
export function buildBlankMenu(): MenuNode[] {
  const out = commandItem("file.paste", canPaste());
  // 网格里（命令已注册）才有：处理对象同工具栏的“批量压缩”，没有选中时是当前列表里的全部图片
  const targets = batchTargets();
  const { entries } = useCatalog.getState();
  const names = targets.map((id) => entries.get(id)?.name ?? "");
  const unavailable = targets.length > 0 && allUnavailable(useThumbs.getState().unavailable, targets);
  const ok = targets.length > 0 && !batchRunning() && !unavailable;
  const batch = [
    ...commandItem("grid.batchCompress", ok && !allNoCompressNames(names)),
    ...commandItem("grid.batchConvert", ok),
  ];
  if (out.length > 0 && batch.length > 0) out.push({ kind: "separator" });
  return [...out, ...batch];
}

/** 弹出空白处菜单；弹出出错不向外抛。 */
export function showBlankMenu(): void {
  const nodes = buildBlankMenu();
  if (nodes.length === 0) return;
  void popup(nodes).catch(() => {
    // 原生菜单弹不出来时没有可做的补救
  });
}

function popupQuietly(nodes: MenuNode[]): void {
  if (nodes.length === 0) return;
  void popup(nodes).catch(() => {
    // 原生菜单弹不出来时没有可做的补救
  });
}

/** 目录树里一行的右键菜单：新建子文件夹、重命名、移到废纸篓，再是“设为素材库”。rel 为 "" 是“全部图片”一行，即当前根目录，只有新建与设为素材库。
 *  素材库、含素材库、收集箱的目录重命名与删除置灰，并加一条置灰的说明项（原生菜单没有悬停提示）。 */
export function buildDirMenu(rel: string): MenuNode[] {
  // 搜索会话里的目录树是虚拟的，没有可登记的真实目录
  if (isSearchRoot(useCatalog.getState().root)) return [];
  const target = rel === "" ? ({ kind: "root" } as const) : ({ kind: "dir", rel } as const);
  const out: MenuNode[] = [{ kind: "item", label: t("menu.dir.newChild"), enabled: true, run: () => startNewDir(rel) }];
  if (rel !== "") {
    const { rootLibs, rootInboxRel } = useLibrary.getState();
    const guard = dirGuard(rel, rootLibs, rootInboxRel);
    const free = guard === null;
    out.push(
      { kind: "item", label: t("menu.dir.rename"), enabled: free, run: () => startRenameDir(rel) },
      { kind: "item", label: t("menu.dir.trash"), enabled: free, run: () => void trashDirNode(rel) },
    );
    if (!free) out.push({ kind: "item", label: t(`dir.guard.${guard}`), enabled: false, run: () => {} });
    out.push({ kind: "separator" });
  }
  out.push({ kind: "item", label: t("annot.makeLibrary"), enabled: true, run: () => void addLibrary(target) });
  return out;
}

/** 删除目录：张数只在递归会话且扫描已完成时可靠（取目录树该节点的合计），否则传 null 一律确认 */
async function trashDirNode(rel: string): Promise<void> {
  const { entries, root, scanning } = useCatalog.getState();
  if (!root?.recursive || scanning) return trashDir(rel, null);
  let n = 0;
  for (const e of entries.values()) if (e.relPath.startsWith(rel + "/")) n++;
  await trashDir(rel, n);
}

export function showDirMenu(rel: string): void {
  const nodes = buildDirMenu(rel);
  if (nodes.length > 0) popupQuietly(nodes);
}

/** 侧栏素材库一行的右键菜单：查找重复图片（离线时置灰）、设为默认（已是默认时置灰）、移除素材库。设置里的素材库列表同用。 */
export function buildLibraryMenu(lib: LibraryInfo): MenuNode[] {
  return [
    { kind: "item", label: t("menu.findDuplicates"), enabled: lib.state !== "offline", run: () => openDupDialog({ id: lib.id, name: lib.name }) },
    { kind: "item", label: t("menu.setDefaultLibrary"), enabled: !lib.isDefault, run: () => void setDefaultLibrary(lib.id) },
    { kind: "item", label: t("menu.removeLibrary"), enabled: true, run: () => void removeLibrary(lib.id) },
  ];
}

export function showLibraryMenu(lib: LibraryInfo): void {
  popupQuietly(buildLibraryMenu(lib));
}

/** 首页素材库页签一行的右键菜单：设为默认（已是默认时置灰）、移除素材库；首页没有查重入口。 */
export function buildStartLibraryMenu(lib: LibraryInfo): MenuNode[] {
  return [
    { kind: "item", label: t("menu.setDefaultLibrary"), enabled: !lib.isDefault, run: () => void setDefaultLibrary(lib.id) },
    { kind: "item", label: t("menu.removeLibrary"), enabled: true, run: () => void removeLibrary(lib.id) },
  ];
}

export function showStartLibraryMenu(lib: LibraryInfo): void {
  popupQuietly(buildStartLibraryMenu(lib));
}

/** 工具栏目录名菜单里的一项：当前根目录在某个素材库里时是不可点的“素材库：X”，否则是“设为素材库”。 */
export function rootLibraryItem(): MenuNode {
  const { rootLibs, libraries } = useLibrary.getState();
  const whole = rootLibs.find((r) => r.rel === "");
  const lib = whole ? libraries.find((l) => l.id === whole.id) : undefined;
  if (lib) return { kind: "item", label: t("menu.libraryOf", { name: lib.name }), enabled: false, run: () => {} };
  return { kind: "item", label: t("annot.makeLibrary"), enabled: true, run: () => void addLibrary({ kind: "root" }) };
}

/** 侧栏智能文件夹一行的右键菜单：改名、编辑条件、删除。 */
export function buildSmartMenu(f: SmartFolder): MenuNode[] {
  return [
    { kind: "item", label: t("smart.rename"), enabled: true, run: () => void renameSmart(f) },
    { kind: "item", label: t("smart.editCond"), enabled: true, run: () => void editSmart(f) },
    { kind: "item", label: t("smart.delete"), enabled: true, run: () => void deleteSmart(f) },
  ];
}

export function showSmartMenu(f: SmartFolder): void {
  popupQuietly(buildSmartMenu(f));
}
