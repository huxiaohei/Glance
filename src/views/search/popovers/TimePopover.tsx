import { useState } from "react";
import { t, type MessageKey } from "../../../i18n";
import type { TimeCond, TimeField, TimePreset } from "../../../ipc/types";
import { useSearch } from "../../../stores/search";
import CommitInput from "../CommitInput";
import Segmented from "../Segmented";
import { update } from "./cond";
import { validDate } from "./validDate";

const FIELDS: TimeField[] = ["collected", "shot", "mtime"];
const PRESETS: TimePreset[] = ["today", "7d", "30d"];

/** 时间：字段三选一，预设三项或两个日期（失焦或回车提交）。 */
export default function TimePopover() {
  const cond = useSearch((s) => s.query.time) as TimeCond | undefined;
  // 条件不存在时所选的字段留在弹层里
  const [fieldState, setField] = useState<TimeField>(cond?.field ?? "collected");
  const field = cond?.field ?? fieldState;
  const preset = cond && "preset" in cond ? cond.preset : null;
  const from = cond && "from" in cond ? cond.from : null;
  const to = cond && "to" in cond ? cond.to : null;

  const pickField = (f: TimeField) => {
    setField(f);
    if (cond) update({ time: { ...cond, field: f } });
  };
  const dates = (patch: { from?: string | null; to?: string | null }) => {
    const v = patch.from ?? patch.to;
    if (typeof v === "string" && !validDate(v)) return;
    update({ time: { field, from: patch.from === undefined ? from : patch.from, to: patch.to === undefined ? to : patch.to } });
  };

  return (
    <div className="fp-body">
      <Segmented<TimeField>
        label={t("filter.time.field")}
        value={field}
        options={FIELDS.map((f) => ({ value: f, label: t(`search.timeField.${f}` as MessageKey) }))}
        onChange={pickField}
      />
      <div className="fp-presets">
        {PRESETS.map((p) => (
          <button
            key={p}
            type="button"
            className={preset === p ? "fp-btn on" : "fp-btn"}
            aria-pressed={preset === p}
            onClick={() => update({ time: { field, preset: p } })}
          >
            {t(`search.timePreset.${p}` as MessageKey)}
          </button>
        ))}
      </div>
      <div className="fp-row">
        <CommitInput type="date" label={t("filter.time.from")} value={from ?? ""} onCommit={(v) => dates({ from: v === "" ? null : v })} />
        <span aria-hidden="true">–</span>
        <CommitInput type="date" label={t("filter.time.to")} value={to ?? ""} onCommit={(v) => dates({ to: v === "" ? null : v })} />
      </div>
    </div>
  );
}
