import { t } from "../../../i18n";
import { setCond } from "../../../lib/searchQuery";
import type { FormatKey } from "../../../ipc/types";
import { useSearch } from "../../../stores/search";
import CheckRow from "../CheckRow";
import { toggled, update, useFacets } from "./cond";

/** 格式：多选，选项与计数来自 search_facets。 */
export default function FormatPopover() {
  const selected = useSearch((s) => s.query.formats) ?? [];
  const facets = useFacets((q) => setCond(q, { formats: undefined }));
  // 已选的格式即使这次没出现在选项里（计数为 0）也留着，免得选了却取消不了
  const rows = [...(facets?.formats ?? [])];
  for (const f of selected) if (!rows.some((r) => r.key === f)) rows.push({ key: f, count: 0 });
  return (
    <div className="fp-body">
      <div className="fp-list">
        {rows.map((r) => (
          <CheckRow
            key={r.key}
            name={r.key.toUpperCase()}
            count={r.count}
            checked={selected.includes(r.key as FormatKey)}
            onToggle={() => update({ formats: toggled(selected, r.key as FormatKey) })}
          />
        ))}
        {facets !== null && rows.length === 0 && <div className="fp-empty">{t("filter.facetsEmpty")}</div>}
      </div>
    </div>
  );
}
