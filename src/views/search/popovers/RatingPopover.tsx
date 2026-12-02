import { t } from "../../../i18n";
import type { RatingCond } from "../../../ipc/types";
import { useSearch } from "../../../stores/search";
import CheckRow from "../CheckRow";
import { update } from "./cond";

/** 星级：至少 N 星（1 到 5），或“没有星级”。 */
export default function RatingPopover() {
  const r = useSearch((s) => s.query.rating) as RatingCond | undefined;
  const min = r && "min" in r ? r.min : 0;
  const none = !!r && "none" in r;
  return (
    <div className="fp-body">
      <div className="fp-presets">
        {[1, 2, 3, 4, 5].map((n) => (
          <button
            key={n}
            type="button"
            className={min === n ? "fp-btn on" : "fp-btn"}
            aria-pressed={min === n}
            aria-label={t("filter.rating.atLeast", { n })}
            onClick={() => update({ rating: { min: n } })}
          >
            {"★".repeat(n)}
          </button>
        ))}
      </div>
      <CheckRow name={t("filter.rating.none")} checked={none} onToggle={() => update({ rating: none ? undefined : { none: true } })} />
    </div>
  );
}
