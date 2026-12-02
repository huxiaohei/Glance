import { useHelp } from "../../app/useKeyboard";
import { memo } from "react";
import { popup } from "../../app/nativeMenu";
import { openFolder, pickAndOpenFolder } from "../../app/openFolder";
import { recentsMenu } from "../../app/recentsMenu";
import { rootLibraryItem } from "../../app/contextMenu";
import { t } from "../../i18n";
import { isSearchRoot, stashedRoot } from "../../lib/rootKind";
import { useSearch } from "../../stores/search";
import type { MenuNode } from "../../app/contextMenu";
import { isScoreSort, type GroupBy, type SortKey } from "../../lib/deriveList";
import { useCatalog } from "../../stores/catalog";
import { needsShotTime } from "../../lib/effectiveListing";
import { CELL_MAX, CELL_MIN, useListView } from "../../stores/listView";
import CompareButton from "../common/CompareButton";
import { loadRecents, useRecents } from "../../stores/recents";
import { allCommands } from "../../app/commands";
import { useBatch } from "../../stores/batch";
import { useGridCtx } from "../../stores/gridCtx";
import { useSelection } from "../../stores/selection";

const SORTS: SortKey[] = ["name", "mtime", "size", "shotTime"];
const GROUPS: GroupBy[] = ["dir", "day"];

/** 常驻的“批量压缩”：有选中时处理选中的图，没有选中时处理当前列表里的全部图片（对象由 grid.batchCompress 决定）。 */
function CompressButton() {
  const selected = useSelection((s) => s.ids.size);
  const total = useGridCtx((s) => s.list.ids.length);
  const busy = useBatch((s) => s.progress !== null);
  const empty = selected === 0 && total === 0;
  const title = busy
    ? t("batch.running")
    : empty
      ? t("toolbar.compress.empty")
      : selected > 0
        ? t("toolbar.compress.selected", { n: selected })
        : t("toolbar.compress.all", { n: total });
  return (
    <button
      type="button"
      disabled={busy || empty}
      title={title}
      onClick={() => allCommands().find((c) => c.id === "grid.batchCompress")?.run({ shift: false, repeat: false })}
    >
      {t("toolbar.compress")}
    </button>
  );
}

/** 菜单项的 run 先清空搜索（Task 27 替换为真正的清空与恢复）。 */
function clearSearchFirst(n: MenuNode): MenuNode {
  if (n.kind !== "item") return n;
  return { ...n, run: () => { useSearch.getState().clear(); n.run(); } };
}

function GridToolbar() {
  const root = useCatalog((s) => s.root);
  const scanning = useCatalog((s) => s.scanning);
  const found = useCatalog((s) => s.entries.size);
  const sort = useListView((s) => s.sort);
  const groupBy = useListView((s) => s.groupBy);
  const metaReady = useCatalog((s) => s.metaReady);
  const metaProgress = useCatalog((s) => s.metaProgress);
  const includeSubdirs = useListView((s) => s.includeSubdirs);
  const cell = useListView((s) => s.cell);
  const inSearch = isSearchRoot(root);
  const stashName = useSearch((s) => stashedRoot(s.stash)?.name);

  const onIncludeSubdirs = (on: boolean) => {
    const { setIncludeSubdirs, sort: curSort, groupBy: curGroup } = useListView.getState();
    setIncludeSubdirs(on);
    // 当前根是非递归打开的：下级目录还没扫描，需要重新扫描
    if (on && root && !root.recursive) {
      void openFolder(root.path, true, {
        // 搜索专用的排序与分组不带进重开的目录
        sort: isScoreSort(curSort) ? undefined : curSort,
        groupBy: curGroup === "none" || curGroup === "dup" ? undefined : curGroup,
      }).then((error) => {
        // 重扫失败：当前仍是非递归的数据，开关恢复成与之一致
        if (error) useListView.getState().setIncludeSubdirs(root.recursive);
      });
    }
  };

  // 用已有的列表立刻弹出菜单，同时在后台重新读取（下次打开菜单时用上），不让点击等后端
  const onPickRoot = async () => {
    void loadRecents();
    const recents = recentsMenu(useRecents.getState().list, root?.path ?? null);
    // 搜索会话：菜单项先清空搜索再打开，不出现“设为素材库”（Task 27 换成带恢复的清空流程）
    const nodes = inSearch ? recents.map(clearSearchFirst) : [...recents, { kind: "separator" as const }, rootLibraryItem()];
    await popup(nodes).catch(() => {});
  };

  return (
    <div className="grid-toolbar">
      <button type="button" className="grid-root" title={inSearch ? undefined : root?.path} onClick={() => void onPickRoot()}>
        {inSearch ? (stashName ?? root?.name) : root?.name}
      </button>
      {scanning && <span className="grid-scanning">{t("grid.scanning", { n: found })}</span>}
      <span className="grid-spacer" />
      <label className="toolbar-field">
        <span className="toolbar-label">{t("toolbar.sort")}</span>
        <select aria-label={t("toolbar.sort")} value={groupBy === "day" ? "shotTime" : sort} disabled={groupBy === "day"} onChange={(e) => useListView.getState().setSort(e.target.value as SortKey)}>
          {SORTS.map((k) => <option key={k} value={k}>{t(`sort.${k}`)}</option>)}
        </select>
      </label>
      <label className="toolbar-field">
        <span className="toolbar-label">{t("toolbar.groupBy")}</span>
        <select aria-label={t("toolbar.groupBy")} value={groupBy} onChange={(e) => useListView.getState().setGroupBy(e.target.value as GroupBy)}>
          {GROUPS.map((k) => <option key={k} value={k}>{t(`groupBy.${k}`)}</option>)}
        </select>
      </label>
      <span className="grid-meta-progress" aria-live="polite">
        {needsShotTime(sort, groupBy) && !metaReady && metaProgress
          ? t("toolbar.readingShotTime", { done: metaProgress.done, total: metaProgress.total })
          : null}
      </span>
      {!inSearch && <label className="toolbar-field">
        <input type="checkbox" checked={includeSubdirs} onChange={(e) => onIncludeSubdirs(e.target.checked)} />
        <span>{t("toolbar.includeSubdirs")}</span>
      </label>}
      <label className="toolbar-field">
        <span className="toolbar-label">{t("toolbar.size")}</span>
        <input
          aria-label={t("toolbar.size")}
          type="range"
          min={CELL_MIN}
          max={CELL_MAX}
          step={1}
          value={cell}
          onChange={(e) => useListView.getState().setCell(Number(e.target.value))}
        />
      </label>
      <CompressButton />
      <CompareButton />
      <button type="button" onClick={() => void pickAndOpenFolder()}>{t("grid.openOther")}</button>
      <button
        type="button"
        className="toolbar-help"
        aria-label={t("help.open")}
        title={`${t("help.open")} (?)`}
        onClick={() => useHelp.setState({ open: true })}
      >
        ?
      </button>
    </div>
  );
}

export default memo(GridToolbar);
