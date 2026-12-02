import { t } from "../../i18n";
import { chips, removeChip } from "../../lib/searchQuery";
import { searchCounts } from "../../lib/searchStatus";
import { useSearch } from "../../stores/search";
import Chip from "./Chip";

/** 搜索结果为空：网格中央“没有找到”、当前条件胶囊（每个可去掉）与没建完索引的说明。 */
export default function NoResults() {
  const query = useSearch((s) => s.query);
  const pending = useSearch((s) => searchCounts(s).pending);
  const offline = useSearch((s) => searchCounts(s).offline);
  return (
    <div className="grid-empty no-results">
      <div>{t("search.status.none")}</div>
      <div className="no-results-chips">
        {chips(query).map((c) => (
          <Chip
            key={c.key}
            active
            label={c.label}
            color={c.color}
            onOpen={() => {}}
            onRemove={() => useSearch.getState().setQuery(removeChip(useSearch.getState().query, c.key))}
          />
        ))}
      </div>
      {pending > 0 && <div>{t("search.status.pending", { n: pending })}</div>}
      {offline > 0 && <div>{t("search.status.offline", { n: offline })}</div>}
    </div>
  );
}
