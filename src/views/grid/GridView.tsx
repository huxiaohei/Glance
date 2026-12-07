import { useVirtualizer } from "@tanstack/react-virtual";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type MouseEvent } from "react";
import { showBlankMenu } from "../../app/contextMenu";
import { pickAndOpenFolder } from "../../app/openFolder";
import { stepFollow, stopFollow } from "../../app/pasteFollow";
import { useImageList } from "../../app/useImageList";
import { t } from "../../i18n";
import { dirTree } from "../../lib/deriveList";
import { GRID_PAD, HEADER_HEIGHT, layoutGrid, rowIndexOf, type Row } from "../../lib/gridLayout";
import { selectOnly } from "../../lib/selection";
import { accumulateWheel } from "../../lib/wheelZoom";
import { pickTier } from "../../lib/pickTier";
import type { RootInfo } from "../../ipc/types";
import { useCatalog } from "../../stores/catalog";
import { EMPTY_GRID_CTX, takePendingScroll, useGridCtx } from "../../stores/gridCtx";
import { useListView } from "../../stores/listView";
import { useNav } from "../../stores/nav";
import { useSelection } from "../../stores/selection";
import Sidebar from "./Sidebar";
import DragBadge from "./DragBadge";
import { saveSmart, updateSmart } from "../../app/smartActions";
import FilterBar from "../search/FilterBar";
import GridToolbar from "./GridToolbar";
import GroupHeader from "./GroupHeader";
import { registerGridCommands } from "./gridCommands";
import StatusBar from "./StatusBar";
import NoResults from "../search/NoResults";
import { libsInvolved } from "../../lib/searchStatus";
import { useLibrary } from "../../stores/library";
import { useSearch } from "../../stores/search";
import ThumbCell from "./ThumbCell";
import { onEyedropperClick, onEyedropperDoubleClick, onEyedropperPointerDown, useEyedropper } from "../../app/eyedropper";
import { useMarquee } from "./useMarquee";
import ExtensionTip from "./ExtensionTip";
import { useThumbDrag } from "./useThumbDrag";
import { useVisibleThumbs } from "./useVisibleThumbs";
import "./grid.css";

const WHEEL_STEP = 16; // Cmd/Ctrl + 滚轮每累积一格调整的格子大小

/** 最后一个 top <= y 的标题行下标（rows 按 top 升序）。 */
function pinnedHeader(rows: Row[], y: number): number {
  let lo = 0, hi = rows.length - 1, found = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (rows[mid].top <= y) { found = mid; lo = mid + 1; } else hi = mid - 1;
  }
  while (found >= 0 && rows[found].kind !== "header") found--;
  return found;
}

/**
 * 打开时 focus 的处理记录。放在组件外：切换语言会重新挂载整个视图树，记录若在组件里就会丢失，
 * 同一次打开的 focus 被再处理一遍（用户被拉回单张视图、选中被改掉）。
 * 按本次打开的 root 对象记：catalog 每次 begin（即每个 generation）给一个新的 root 对象。
 */
let follow: { root: RootInfo; active: boolean } | null = null;

/** 空白处（含分组标题、空目录提示）右键：只弹“粘贴”。缩略图格子自己处理，这里用 closest 排除。 */
function onBlankContextMenu(e: MouseEvent<HTMLDivElement>): void {
  if ((e.target as Element).closest(".thumb-cell, .ext-tip")) return;
  e.preventDefault();
  showBlankMenu();
}

/** hidden：单张视图盖在上面。只隐藏（visibility + pointer-events），不卸载，虚拟器与滚动位置保留。 */
export default function GridView({ hidden = false }: { hidden?: boolean }) {
  const root = useCatalog((s) => s.root);
  const entries = useCatalog((s) => s.entries);
  const scanning = useCatalog((s) => s.scanning);
  const rootGone = useCatalog((s) => s.rootGone);
  const listVersion = useCatalog((s) => s.listVersion);
  const dirs = useCatalog((s) => s.dirs);
  const dirsVersion = useCatalog((s) => s.dirsVersion);
  const includeSubdirs = useListView((s) => s.includeSubdirs);
  const dirFilter = useListView((s) => s.dirFilter);
  const cell = useListView((s) => s.cell);
  const selectedIds = useSelection((s) => s.ids);
  const focusId = useSelection((s) => s.focus);
  const rootPath = root?.path;
  const tier = pickTier(cell, window.devicePixelRatio);

  // 目录树按 catalog.listVersion 缓存；滚动、缩略图事件和尺寸补全不会触发重算
  const list = useImageList();
  const tree = useMemo(() => dirTree(entries.values(), dirs), [listVersion, dirsVersion]);

  const [scroller, setScroller] = useState<HTMLDivElement | null>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  useEffect(() => {
    if (!scroller) return;
    const measure = () => setSize({ width: scroller.clientWidth, height: scroller.clientHeight });
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(scroller);
    return () => ro.disconnect();
  }, [scroller]);

  const layout = useMemo(() => layoutGrid(list, Math.max(0, size.width - GRID_PAD * 2), cell), [list, size.width, cell]);

  const virtualizer = useVirtualizer({
    count: layout.rows.length,
    getScrollElement: () => scroller,
    // 行高加上到下一行的间距，使总高度恰为 layout.totalHeight
    estimateSize: (i) => {
      const next = layout.rows[i + 1];
      return next ? next.top - layout.rows[i].top : layout.rows[i].height;
    },
    overscan: 4,
    scrollPaddingStart: HEADER_HEIGHT, // 滚入可见范围时不被吸顶的分组标题挡住
  });
  // estimateSize 不在虚拟器的缓存依赖里：布局变化（换目录、列数变化）后须手动让它重算
  useLayoutEffect(() => virtualizer.measure(), [virtualizer, layout]);
  // 列表与布局发布给命令与指针处理（它们不各自派生列表）
  useLayoutEffect(() => {
    useGridCtx.setState({
      list,
      layout,
      reveal: (id) => {
        const i = rowIndexOf(layout, id);
        if (i >= 0) virtualizer.scrollToIndex(i, { align: "auto" });
      },
      scrollTop: () => scroller?.scrollTop ?? 0,
    });
  }, [list, layout, virtualizer, scroller]);
  useLayoutEffect(() => () => useGridCtx.setState(EMPTY_GRID_CTX), []);
  // 拍摄时间读完后列表自动重排（只此一次）：焦点图可能被排到视口外，布局生效后把它滚回可见。
  // 只在 metaReady 由假变真且列表对象因此换了时触发；用户切排序 / 分组、条目增删、折叠都不走这里。
  const metaReady = useCatalog((s) => s.metaReady);
  const prevMeta = useRef({ metaReady, list });
  useLayoutEffect(() => {
    const prev = prevMeta.current;
    prevMeta.current = { metaReady, list };
    if (!metaReady || prev.metaReady || prev.list === list) return;
    const focus = useSelection.getState().focus;
    if (focus !== null) useGridCtx.getState().reveal(focus);
  }, [metaReady, list]);
  useEffect(() => registerGridCommands(), []);

  // 打开带 focus（打开单张图片，或从最近目录恢复上次看到的图片）：该条目到达且已在布局里后，选中并滚到它；
  // 打开单张图片还进入单张视图，从最近目录恢复则只在网格里选中并定位（见 catalog.restored）。每次打开只做一次。
  // 扫描期间后到的批次可能排在它前面、把它挤出视口：布局每次变化都再滚一次，扫描结束时再滚最后一次。
  // 用户一接手（在滚动区滚轮或按下指针，或选中不再恰好是这张）就停止，本次打开不再跟随。
  useEffect(() => {
    if (!scroller) return;
    const stop = () => {
      if (follow) follow.active = false;
      stopFollow(); // 粘贴后的跟随同样在用户接手时停止
    };
    scroller.addEventListener("wheel", stop, { passive: true });
    scroller.addEventListener("pointerdown", stop);
    return () => {
      scroller.removeEventListener("wheel", stop);
      scroller.removeEventListener("pointerdown", stop);
    };
  }, [scroller]);
  useEffect(() => {
    if (!root || root.focus === null) return;
    const id = root.focus;
    if (size.height === 0 || !entries.has(id) || rowIndexOf(layout, id) < 0) return;
    const f = follow;
    if (f?.root !== root) {
      follow = { root, active: scanning };
      useSelection.getState().set(selectOnly(id));
      useGridCtx.getState().reveal(id);
      // 从最近目录恢复时不进入单张视图（要恢复到单张视图须另记“上次所在视图”）；打开图片文件（拖入、对话框）才进入
      if (!useCatalog.getState().restored) useNav.getState().openSingle(id);
      return;
    }
    if (!f.active) return;
    const sel = useSelection.getState();
    if (sel.focus !== id || sel.ids.size !== 1 || !sel.ids.has(id)) {
      f.active = false;
      return;
    }
    useGridCtx.getState().reveal(id);
    if (!scanning) f.active = false;
  }, [root, entries, layout, size.height, scanning]);
  // 粘贴后跟随新图（见 app/pasteFollow）：条目或布局每变一次走一步。普通 effect 晚于上面发布 useGridCtx 的
  // layoutEffect，stepFollow 里的 reveal 用的是包含新图的布局。单张视图盖在上面时照样跑，回到网格时选中的是新图。
  useEffect(() => {
    stepFollow(entries, list);
  }, [entries, layout]);
  // 排序、筛选、折叠、格子大小变化与刷新（同一路径重新打开）都不回到顶部，只有换根目录才回到顶部
  useLayoutEffect(() => {
    if (scroller) scroller.scrollTop = 0;
  }, [scroller, rootPath]);
  // 清空搜索恢复暂存的文件夹（见 app/searchStash）：该会话第一次有布局时写回进入搜索前的滚动位置。
  // 排在上面的“换根回到顶部”之后；条目在 begin 时已放回，第一次布局就是完整的列表
  useLayoutEffect(() => {
    if (!scroller || !root || size.height === 0 || layout.rows.length === 0) return;
    const top = takePendingScroll(root.generation);
    if (top !== null) scroller.scrollTop = top;
  }, [scroller, root, layout, size.height]);
  const scrollTop = virtualizer.scrollOffset ?? 0;
  useVisibleThumbs(layout, scrollTop, size.height, tier);
  // 空白处的指针处理（单击清空、框选）都在这里
  const picking = useEyedropper((s) => s.active);
  const marquee = useMarquee(scroller, layout, cell, !hidden);
  // 格子上的按下与拖动（拖起来、徽标、取消）
  useThumbDrag(scroller, !hidden);

  // Cmd/Ctrl + 滚轮调格子大小。React 的 onWheel 是被动监听，preventDefault 拦不住页面缩放，须手动挂非被动监听。
  const wheelAcc = useRef(0);
  useEffect(() => {
    if (!scroller) return;
    const onWheel = (e: WheelEvent) => {
      if (!e.ctrlKey && !e.metaKey) return;
      e.preventDefault();
      if (e.deltaY === 0) return;
      // 触控板捏合会连发大量小增量事件：累积满一格（100）才走一步
      const { acc, steps } = accumulateWheel(wheelAcc.current, e.deltaY, e.deltaMode);
      wheelAcc.current = acc;
      const dir = Math.sign(steps);
      for (let i = 0; i < Math.abs(steps); i++) {
        const { cell: cur, setCell } = useListView.getState();
        setCell(cur + dir * WHEEL_STEP);
      }
    };
    scroller.addEventListener("wheel", onWheel, { passive: false });
    return () => scroller.removeEventListener("wheel", onWheel);
  }, [scroller]);

  // 隐藏时焦点若还留在网格里（例如工具栏的下拉框），按键会被当成在输入框里、回车空格会触发看不见的按钮：
  // 网格设为 inert，并把焦点移走
  const viewRef = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (!hidden) return;
    const active = document.activeElement;
    if (active instanceof HTMLElement && viewRef.current?.contains(active)) active.blur();
  }, [hidden]);

  const openOther = useCallback(() => void pickAndOpenFolder(), []);

  // 绝对定位的虚拟行里 sticky 不起作用：用一个零高度的 sticky 容器承载"当前分组标题"浮层，
  // 下一个标题顶上来时把它推出去。
  const pinned = pinnedHeader(layout.rows, scrollTop);
  const pinnedRow = pinned >= 0 ? layout.rows[pinned] : null;
  let push = 0;
  if (pinned >= 0) {
    for (let i = pinned + 1; i < layout.rows.length; i++) {
      const r = layout.rows[i];
      if (r.kind === "header") { push = Math.min(0, r.top - scrollTop - r.height); break; }
    }
  }

  // 根目录已不在：剩下的条目也都指向不存在的文件，直接显示空状态
  const empty = rootGone || (!scanning && list.groups.length === 0);
  const total = list.groups.reduce((n, g) => n + g.total, 0);
  const searching = useSearch((s) => s.active || s.mode !== "idle");
  const rootLibs = useLibrary((s) => s.rootLibs);
  // 库数取当前列表里可见的图（含目录筛选；折叠的组里的图不算）；张数取各组总数
  // 查重结果里每组第一张：要保留的那张
  const keepIds = useMemo(() => {
    const keep = new Set<number>();
    if (list.groupBy !== "dup") return keep;
    for (const g of list.groups) if (g.key !== "" && g.count > 0) keep.add(list.ids[g.start]);
    return keep;
  }, [list]);
  const libs = useMemo(() => (searching ? libsInvolved(list.ids, entries, rootLibs) : 0), [searching, list, entries, rootLibs]);
  // 不含子目录时列表为空，但当前范围内其实有下级图片：提示打开“包含子目录”
  const hintSubdirs = empty && !rootGone && !includeSubdirs &&
    (dirFilter === null ? tree.length > 0 : tree.some((n) => n.dir === dirFilter && n.total > n.count));

  return (
    <div ref={viewRef} className={hidden ? "grid-view grid-hidden" : "grid-view"} inert={hidden}>
      <GridToolbar />
      <FilterBar onSaveSmart={() => void saveSmart()} onUpdateSmart={() => void updateSmart()} />
      <div className="grid-progress">{scanning && <div className="grid-progress-bar" />}</div>
      <div className="grid-body">
        <Sidebar nodes={tree} total={entries.size} />
        <div className="grid-main" onContextMenu={onBlankContextMenu}>
          <ExtensionTip />
          {empty && searching && !rootGone ? (
            <NoResults />
          ) : empty ? (
            <div className="grid-empty">
              <div>{t(rootGone ? "grid.rootGone" : "grid.empty")}</div>
              {hintSubdirs && <div>{t("grid.emptyHintSubdirs")}</div>}
              <button type="button" onClick={openOther}>{t("grid.openOther")}</button>
            </div>
          ) : (
            <div
              className={picking ? "grid-scroll eyedropper" : "grid-scroll"}
              ref={setScroller}
              onPointerDownCapture={onEyedropperPointerDown}
              onClickCapture={onEyedropperClick}
              onDoubleClickCapture={onEyedropperDoubleClick}
            >
              <div className="grid-pin">
                {pinnedRow?.kind === "header" && (
                  <div className="grid-pin-inner" style={{ transform: `translateY(${push}px)` }}>
                    <GroupHeader groupKey={pinnedRow.key} groupBy={list.groupBy} total={pinnedRow.total} collapsed={pinnedRow.count !== pinnedRow.total} />
                  </div>
                )}
              </div>
              <div className="grid-canvas" style={{ height: virtualizer.getTotalSize() }}>
                {virtualizer.getVirtualItems().map((v) => {
                  const row = layout.rows[v.index];
                  if (!row) return null;
                  return (
                    <div
                      key={v.key}
                      className={row.kind === "header" ? "grid-row grid-row-header" : "grid-row"}
                      style={{ height: row.height, transform: `translateY(${row.top}px)` }}
                    >
                      {row.kind === "header" ? (
                        <GroupHeader groupKey={row.key} groupBy={list.groupBy} total={row.total} collapsed={row.count !== row.total} />
                      ) : (
                        row.ids.map((id) => {
                          const entry = entries.get(id);
                          return entry ? (
                            <ThumbCell
                              key={id}
                              entry={entry}
                              cell={cell}
                              selected={selectedIds.has(id)}
                              focused={focusId === id}
                              groupBy={list.groupBy}
                              keep={keepIds.has(id)}
                            />
                          ) : null;
                        })
                      )}
                    </div>
                  );
                })}
                {marquee && (
                  <div
                    className="grid-marquee"
                    style={{
                      left: GRID_PAD + Math.min(marquee.x0, marquee.x1),
                      top: Math.min(marquee.y0, marquee.y1),
                      width: Math.abs(marquee.x1 - marquee.x0),
                      height: Math.abs(marquee.y1 - marquee.y0),
                    }}
                  />
                )}
              </div>
            </div>
          )}
        </div>
      </div>
      <StatusBar total={total} libs={libs} />
      <DragBadge />
    </div>
  );
}
