import { t } from "../../../i18n";
import type { Range as R, SizeCond } from "../../../ipc/types";
import { sameQuery } from "../../../lib/searchQuery";
import { useSearch } from "../../../stores/search";
import { update } from "./cond";
import Range from "./Range";

/** 后端 u32 的上界：更大的值会让查询反序列化失败。 */
const U32_MAX = 4294967295;

const PRESETS: { key: "p1080" | "p4k" | "small"; size: SizeCond }[] = [
  { key: "p1080", size: { short: [1080, null] } },
  { key: "p4k", size: { long: [3840, null] } },
  { key: "small", size: { long: [null, 511] } },
];

/** 尺寸：三个预设，或最短边 / 最长边各自的上下限（像素）。 */
export default function SizePopover() {
  const size = useSearch((s) => s.query.size);
  const set = (edge: "short" | "long") => (r: R<number>) => update({ size: { ...size, [edge]: r } });
  const same = (a: SizeCond | undefined, b: SizeCond) =>
    sameQuery({ text: "", scope: { kind: "all" }, size: a ?? {} }, { text: "", scope: { kind: "all" }, size: b });
  return (
    <div className="fp-body">
      <div className="fp-presets">
        {PRESETS.map((p) => (
          <button
            key={p.key}
            type="button"
            className={same(size, p.size) ? "fp-btn on" : "fp-btn"}
            aria-pressed={same(size, p.size)}
            onClick={() => update({ size: p.size })}
          >
            {t(`filter.size.${p.key}`)}
          </button>
        ))}
      </div>
      <div className="fp-row">
        <span className="fp-label">{t("filter.size.short")}</span>
        <Range minLabel={t("filter.size.shortMin")} maxLabel={t("filter.size.shortMax")} value={size?.short} max={U32_MAX} onCommit={set("short")} />
      </div>
      <div className="fp-row">
        <span className="fp-label">{t("filter.size.long")}</span>
        <Range minLabel={t("filter.size.longMin")} maxLabel={t("filter.size.longMax")} value={size?.long} max={U32_MAX} onCommit={set("long")} />
      </div>
      <div className="fp-note">{t("filter.size.unit")}</div>
    </div>
  );
}
