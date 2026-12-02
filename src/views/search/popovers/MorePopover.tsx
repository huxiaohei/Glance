import { t } from "../../../i18n";
import { setCond } from "../../../lib/searchQuery";
import { useSearch } from "../../../stores/search";
import CheckRow from "../CheckRow";
import { toggled, update, useFacets, useHasLibrary } from "./cond";
import Range from "./Range";

type Flag = "alpha" | "animated" | "gps" | "ai" | "source";
const MB = 1024 * 1024;
const round1 = (n: number) => Math.round(n * 10) / 10;

/** 更多：带透明、动图、有拍摄位置、有 AI 生图信息、有来源（开关），文件大小上下限，来源网站，相机型号。 */
export default function MorePopover() {
  const more = useSearch((s) => s.query.more);
  const hasLib = useHasLibrary();
  const facets = useFacets((q) => setCond(q, { more: { ...q.more, domains: undefined, cameras: undefined } }));
  const flags: Flag[] = hasLib ? ["alpha", "animated", "gps", "ai", "source"] : ["alpha", "animated", "gps", "ai"];
  const set = (patch: NonNullable<typeof more>) => update({ more: { ...more, ...patch } });
  const list = (key: "cameras" | "domains", items: { name: string; count: number }[] | undefined) => {
    const cur = more?.[key] ?? [];
    const rows = [...(items ?? [])];
    for (const n of cur) if (!rows.some((r) => r.name === n)) rows.push({ name: n, count: 0 });
    return rows.map((r) => (
      <CheckRow key={r.name} name={r.name} count={r.count} checked={cur.includes(r.name)} onToggle={() => set({ [key]: toggled(cur, r.name) })} />
    ));
  };
  return (
    <div className="fp-body">
      <div className="fp-list">
        {flags.map((k) => (
          <CheckRow key={k} name={t(`search.chip.${k}`)} checked={more?.[k] === true} onToggle={() => set({ [k]: more?.[k] === true ? undefined : true })} />
        ))}
      </div>
      <div className="fp-row">
        <span className="fp-label">{t("filter.more.bytes")}</span>
        <Range
          minLabel={t("filter.more.bytesMin")}
          maxLabel={t("filter.more.bytesMax")}
          value={more?.bytes}
          toDisplay={(n) => round1(n / MB)}
          fromDisplay={(n) => Math.round(n * MB)}
          max={Number.MAX_SAFE_INTEGER}
          onCommit={(r) => set({ bytes: r })}
        />
      </div>
      {hasLib && (facets?.domains.length ?? 0) + (more?.domains?.length ?? 0) > 0 && (
        <>
          <div className="fp-label">{t("filter.more.domains")}</div>
          <div className="fp-list">{list("domains", facets?.domains)}</div>
        </>
      )}
      {(facets?.cameras.length ?? 0) + (more?.cameras?.length ?? 0) > 0 && (
        <>
          <div className="fp-label">{t("filter.more.cameras")}</div>
          <div className="fp-list">{list("cameras", facets?.cameras)}</div>
        </>
      )}
    </div>
  );
}
