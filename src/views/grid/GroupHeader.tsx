import type { MouseEvent } from "react";
import { t } from "../../i18n";
import type { GroupBy } from "../../lib/deriveList";
import { formatDay } from "../../lib/shotTime";
import { selectGroup } from "../../lib/selection";
import { useGridCtx } from "../../stores/gridCtx";
import { useListView } from "../../stores/listView";
import { useSelection } from "../../stores/selection";

interface Props { groupKey: string; groupBy: GroupBy; total: number; collapsed: boolean }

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
      <span className="group-name">{groupBy === "day" ? formatDay(groupKey) : groupKey === "" ? t("grid.rootGroup") : groupKey}</span>
      <button
        type="button"
        className="group-select"
        aria-label={t("grid.selectGroup")}
        onClick={(e) => onSelectGroup(e, groupKey)}
      >
        {t("grid.selectGroup")}
      </button>
      <span className="group-count">{t("grid.count", { n: total })}</span>
    </div>
  );
}
