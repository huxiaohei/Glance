import { useEffect, useMemo, useState } from "react";
import { ensureTags } from "../../../app/annotActions";
import { t } from "../../../i18n";
import type { TagsCond } from "../../../ipc/types";
import { tagKey } from "../../../lib/tagSuggest";
import { useLibrary } from "../../../stores/library";
import { useSearch } from "../../../stores/search";
import CheckRow from "../CheckRow";
import Segmented from "../Segmented";
import { toggled, update } from "./cond";

type Mode = "all" | "any";

/** 标签：输入框过滤、复选（含层级与计数）、“匹配 全部 / 任一”、“没有标签”。 */
export default function TagsPopover() {
  const cond = useSearch((s) => s.query.tags) as TagsCond | undefined;
  const all = useLibrary((s) => s.tags);
  const [filter, setFilter] = useState("");
  // 名单空时条件不存在，所选的匹配方式留在弹层里
  const [mode, setMode] = useState<Mode>(cond && "names" in cond ? cond.mode : "all");
  const none = !!cond && "none" in cond;
  const names = cond && "names" in cond ? cond.names : [];

  useEffect(() => ensureTags(), []);

  const shown = useMemo(() => {
    const f = tagKey(filter.trim());
    return (all ?? []).filter((x) => f === "" || tagKey(x.name).includes(f));
  }, [all, filter]);

  const toggle = (name: string) => {
    const same = names.find((n) => tagKey(n) === tagKey(name)) ?? name;
    update({ tags: { names: toggled(names, same), mode } });
  };
  const pickMode = (m: Mode) => {
    setMode(m);
    if (names.length > 0) update({ tags: { names, mode: m } });
  };

  return (
    <div className="fp-body">
      <input
        className="filter-input fp-search"
        type="search"
        placeholder={t("filter.tags.search")}
        aria-label={t("filter.tags.search")}
        value={filter}
        disabled={none}
        onChange={(e) => setFilter(e.target.value)}
      />
      <div className="fp-list">
        {shown.map((x) => (
          <CheckRow
            key={x.name}
            name={x.name}
            text={x.name.split("/").pop()}
            count={x.count}
            indent={x.depth}
            disabled={none}
            checked={names.some((n) => tagKey(n) === tagKey(x.name))}
            onToggle={() => toggle(x.name)}
          />
        ))}
        {all !== null && shown.length === 0 && <div className="fp-empty">{t("filter.tags.empty")}</div>}
      </div>
      <div className="fp-row">
        <span className="fp-label">{t("filter.match")}</span>
        <Segmented<Mode>
          label={t("filter.match")}
          value={mode}
          options={[{ value: "all", label: t("filter.match.all") }, { value: "any", label: t("filter.match.any") }]}
          onChange={pickMode}
        />
      </div>
      <CheckRow name={t("filter.tags.none")} checked={none} onToggle={() => update({ tags: none ? undefined : { none: true } })} />
    </div>
  );
}
