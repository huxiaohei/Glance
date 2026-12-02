import { t, type MessageKey } from "../../../i18n";
import type { OrientCond } from "../../../ipc/types";
import { useSearch } from "../../../stores/search";
import Segmented from "../Segmented";
import { update } from "./cond";

type Shape = "landscape" | "portrait" | "square";
const SHAPES: Shape[] = ["landscape", "portrait", "square"];
const RATIOS = ["16:9", "4:3", "1:1", "3:4", "9:16"];

/** 方向：横 / 竖 / 方，或比例五选一（再点一次取消）。 */
export default function OrientPopover() {
  const o = useSearch((s) => s.query.orient) as OrientCond | undefined;
  const shape = o && "shape" in o ? o.shape : null;
  const ratio = o && "ratio" in o ? o.ratio : null;
  return (
    <div className="fp-body">
      <Segmented<Shape>
        label={t("filter.orient.shape")}
        value={shape}
        options={SHAPES.map((s) => ({ value: s, label: t(`search.shape.${s}` as MessageKey) }))}
        onChange={(s) => update({ orient: { shape: s } })}
      />
      <div className="fp-label">{t("filter.orient.ratio")}</div>
      <div className="fp-presets">
        {RATIOS.map((r) => (
          <button
            key={r}
            type="button"
            className={ratio === r ? "fp-btn on" : "fp-btn"}
            aria-pressed={ratio === r}
            onClick={() => update({ orient: ratio === r ? undefined : { ratio: r } })}
          >
            {r}
          </button>
        ))}
      </div>
    </div>
  );
}
