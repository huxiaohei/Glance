import type { MouseEvent } from "react";
import { t } from "../../i18n";
import type { ListGroupBy } from "../../lib/deriveList";
import { formatDay } from "../../lib/shotTime";
import { selectGroup } from "../../lib/selection";
import { useGridCtx } from "../../stores/gridCtx";
import { useListView } from "../../stores/listView";
import { useSelection } from "../../stores/selection";

interface Props { groupKey: string; groupBy: ListGroupBy; total: number; collapsed: boolean }

function groupName(groupBy: ListGroupBy, key: string, total: number): string {
  if (groupBy === "day") return formatDay(key);
  if (groupBy === "dup") return key === "" ? t("grid.dupNone") : t("grid.dupGroup", { n: key, c: total });
  return key === "" ? t("grid.rootGroup") : key;
}

function onSelectGroup(e: MouseEvent<HTMLButtonElement>, key: string): void {
  e.stopPropagation(); // 不触发标题的折叠
  const sel = useSelection.getState();
  sel.set(selectGroup(sel, useGridCtx.getState().list, key));
}

export default function GroupHeader({ groupKey, groupBy, total, collapsed }: Props) {
  return (
    <div
      className={collapsed ? "group-header group-header-collapsed" : "group-header"}
      onClick={() => useListView.getState().toggleCollapsed(groupKey, groupBy)}
    >
      <span className="group-arrow" aria-hidden="true">▾</span>
      <span className="group-name">{groupName(groupBy, groupKey, total)}</span>
      <button
        type="button"
        className="group-select"
        aria-label={t("grid.selectGroup")}
        onClick={(e) => onSelectGroup(e, groupKey)}
      >
        {t("grid.selectGroup")}
      </button>
      {/* 查重的组标题自己带张数（“第 3 组 · 4 张”），不再重复 */}
      {!(groupBy === "dup" && groupKey !== "") && <span className="group-count">{t("grid.count", { n: total })}</span>}
    </div>
  );
}
