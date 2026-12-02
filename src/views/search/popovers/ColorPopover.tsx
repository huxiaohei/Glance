import { useRef, useState, type KeyboardEvent, type PointerEvent } from "react";
import { DEFAULT_CLOSENESS, DEFAULT_MIN_SHARE, writeColor } from "../../../app/colorCond";
import { startEyedropper } from "../../../app/eyedropper";
import { t, type MessageKey } from "../../../i18n";
import type { ColorCond } from "../../../ipc/types";
import { hexToRgb, hsvToRgb, PRESETS, rgbToHex } from "../../../lib/oklab";
import { removeChip } from "../../../lib/searchQuery";
import { useCatalog } from "../../../stores/catalog";
import { useFilterUi } from "../../../stores/filterUi";
import { useSearch } from "../../../stores/search";
import Slider from "../Slider";

type Hsv = [number, number, number];

function rgbToHsv(r: number, g: number, b: number): Hsv {
  const [R, G, B] = [r / 255, g / 255, b / 255];
  const max = Math.max(R, G, B);
  const d = max - Math.min(R, G, B);
  let h = 0;
  if (d > 0) h = max === R ? ((G - B) / d + 6) % 6 : max === G ? (B - R) / d + 2 : (R - G) / d + 4;
  return [h * 60, max === 0 ? 0 : d / max, max];
}

/** 取色器自己的画面（饱和度 / 明度的明暗渐变、色相条、指示圈）：是被选的颜色本身，不属于界面主题。 */
const SV_SHADE = "linear-gradient(to top, #000, transparent), linear-gradient(to right, #fff, transparent)";
const HUE_BAR = "linear-gradient(to right, #f00, #ff0, #0f0, #0ff, #00f, #f0f, #f00)";
const RING = { border: "2px solid #fff", boxShadow: "0 0 0 1px rgba(0, 0, 0, 0.5)" };

const hexOfHsv = (hsv: Hsv) => rgbToHex(...hsvToRgb(hsv[0], hsv[1], hsv[2]));
const clamp01 = (v: number) => Math.min(1, Math.max(0, v));
const closenessKey = (c: number) => (c < 0.34 ? "strict" : c <= 0.66 ? "mid" : "loose");

/** 现在显示在方块里的颜色：十六进制条件按它算；预设没有精确的值，用它的显示色（渐变的预设取不到，用默认）。 */
function startHsv(cond: ColorCond | undefined): Hsv {
  if (cond && "hex" in cond.target) {
    const rgb = hexToRgb(cond.target.hex);
    if (rgb) return rgbToHsv(...rgb);
  }
  if (cond && "preset" in cond.target) {
    const key = cond.target.preset;
    const rgb = hexToRgb(PRESETS.find((p) => p.key === key)?.swatch ?? "");
    if (rgb) return rgbToHsv(...rgb);
  }
  return [340, 0.7, 0.88];
}

/** 当前结果条数，复用现成的结果（不再单独查询）：原地过滤是命中集合，搜索会话与没有搜索时是目录会话里的条目数。 */
function useResultCount(): number {
  const inPlace = useSearch((s) => s.inPlace);
  const entries = useCatalog((s) => s.entries.size);
  return inPlace ? inPlace.ids.size : entries;
}

/**
 * 颜色（设计 10.2 / 吸管）：16 格预设、饱和度 / 明度方块 + 色相条、十六进制、吸管；
 * “接近程度”“在画面中至少占”两个滑块；底部实时条数与“清除”。
 * 编辑 filterUi.open.index 指的那个颜色条件；没有就是新增，选了颜色才写进查询。
 * 方块与色相条拖动中只改本地预览，松手才写查询（每次写都会触发一次搜索）。
 */
export default function ColorPopover() {
  const [index, setIndex] = useState<number | null>(() => useFilterUi.getState().open?.index ?? null);
  const cond = useSearch((s) => (index === null ? undefined : s.query.colors?.[index]));
  const count = useResultCount();
  const [closeness, setCloseness] = useState(cond?.closeness ?? DEFAULT_CLOSENESS);
  const [share, setShare] = useState(Math.round((cond?.minShare ?? DEFAULT_MIN_SHARE) * 100));
  const [hsv, setHsv] = useState<Hsv>(() => startHsv(cond));
  const hexOfCond = cond && "hex" in cond.target ? cond.target.hex.toUpperCase() : "";
  const [text, setText] = useState(hexOfCond);
  const svRef = useRef<HTMLDivElement>(null);
  const dragging = useRef(false);

  const write = (patch: Partial<ColorCond>) => {
    const at = writeColor(index, patch);
    if (at !== null) setIndex(at);
  };
  const writeHex = (hex: string, from: Hsv) => {
    setHsv(from);
    setText(hex);
    write({ target: { hex }, closeness, minShare: share / 100 });
  };

  const commitText = (value: string) => {
    const rgb = hexToRgb(value);
    if (!rgb) return false;
    writeHex(rgbToHex(...rgb), rgbToHsv(...rgb));
    return true;
  };

  const svAt = (e: PointerEvent<HTMLDivElement>): Hsv => {
    const r = svRef.current!.getBoundingClientRect();
    const s = clamp01((e.clientX - r.left) / r.width);
    const v = 1 - clamp01((e.clientY - r.top) / r.height);
    return [hsv[0], s, v];
  };
  const svKey = (e: KeyboardEvent<HTMLDivElement>) => {
    const d = e.shiftKey ? 0.1 : 0.02;
    const move: Record<string, [number, number]> = { ArrowLeft: [-d, 0], ArrowRight: [d, 0], ArrowUp: [0, d], ArrowDown: [0, -d] };
    const m = move[e.key];
    if (!m) return;
    e.preventDefault();
    setHsv([hsv[0], clamp01(hsv[1] + m[0]), clamp01(hsv[2] + m[1])]);
  };

  const previewHex = hexOfHsv(hsv);
  const clear = () => {
    const s = useSearch.getState();
    if (index !== null && s.query.colors?.[index]) s.setQuery(removeChip(s.query, `color:${index}`));
    useFilterUi.getState().close();
  };
  const anchor = () => {
    const el = document.querySelector<HTMLElement>(".filter-popover");
    const r = el?.getBoundingClientRect();
    return r ? { x: r.left, y: r.top } : useFilterUi.getState().open?.anchor ?? { x: 0, y: 0 };
  };

  return (
    <div className="fp-body fp-color">
      <div className="color-pal">
        {PRESETS.map((p) => {
          const on = !!cond && "preset" in cond.target && cond.target.preset === p.key;
          const name = t(`search.preset.${p.key}` as MessageKey);
          return (
            <button
              key={p.key}
              type="button"
              data-testid="swatch"
              className={on ? "color-swatch on" : "color-swatch"}
              style={{ background: p.swatch }}
              aria-label={name}
              aria-pressed={on}
              title={name}
              onClick={() => {
                setText("");
                write({ target: { preset: p.key }, closeness, minShare: share / 100 });
              }}
            />
          );
        })}
      </div>
      <div className="color-note">{t("filter.color.presetsNote")}</div>
      <div className="color-pick">
        <div
          ref={svRef}
          data-testid="sv"
          className="color-sv"
          tabIndex={0}
          role="group"
          aria-label={t("filter.color.sv")}
          style={{ backgroundColor: `hsl(${hsv[0]} 100% 50%)`, backgroundImage: SV_SHADE }}
          onPointerDown={(e) => {
            dragging.current = true;
            e.currentTarget.setPointerCapture?.(e.pointerId);
            setHsv(svAt(e));
          }}
          onPointerMove={(e) => {
            if (dragging.current) setHsv(svAt(e));
          }}
          onPointerUp={(e) => {
            if (!dragging.current) return;
            dragging.current = false;
            const next = svAt(e);
            writeHex(hexOfHsv(next), next);
          }}
          onKeyDown={svKey}
          onKeyUp={(e) => e.key.startsWith("Arrow") && writeHex(previewHex, hsv)}
        >
          <b style={{ ...RING, left: `${hsv[1] * 100}%`, top: `${(1 - hsv[2]) * 100}%` }} />
        </div>
        <div className="color-side">
          <label className="color-hex">
            <span className="color-dot" style={{ background: text && hexToRgb(text) ? text : previewHex }} aria-hidden="true" />
            <input
              className="filter-input"
              aria-label={t("filter.color.hex")}
              aria-invalid={text !== "" && !hexToRgb(text)}
              spellCheck={false}
              placeholder="#RRGGBB"
              value={text}
              onChange={(e) => {
                setText(e.target.value);
                if (/^#?[0-9a-f]{6}$/i.test(e.target.value.trim())) commitText(e.target.value);
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter") commitText(text);
              }}
              onBlur={() => {
                if (text && !commitText(text)) setText(hexOfCond);
              }}
            />
          </label>
          <button type="button" className="fp-btn" onClick={() => startEyedropper(index, anchor())}>
            {t("filter.color.eyedropper")}
          </button>
        </div>
      </div>
      <Slider
        label={t("filter.color.hue")}
        className="hue"
        style={{ background: HUE_BAR }}
        min={0}
        max={360}
        value={Math.round(hsv[0])}
        onChange={(h) => setHsv([h, hsv[1], hsv[2]])}
        onCommit={(h) => writeHex(hexOfHsv([h, hsv[1], hsv[2]]), [h, hsv[1], hsv[2]])}
      />
      <div className="color-lbl">
        <span>{t("filter.color.closeness")}</span>
        <span>{t(`filter.color.closeness.${closenessKey(closeness)}` as MessageKey)}</span>
      </div>
      <Slider
        label={t("filter.color.closeness")}
        min={0}
        max={1}
        step={0.05}
        value={closeness}
        onChange={setCloseness}
        onCommit={(v) => cond && write({ closeness: v })}
      />
      <div className="color-lbl">
        <span>{t("filter.color.minShare")}</span>
        <span>{share}%</span>
      </div>
      <Slider
        label={t("filter.color.minShare")}
        min={1}
        max={80}
        value={share}
        onChange={setShare}
        onCommit={(v) => cond && write({ minShare: v / 100 })}
      />
      <div className="color-foot">
        <span className="color-live" aria-live="polite">{t("filter.color.live", { n: count })}</span>
        <button type="button" className="fp-btn" onClick={clear}>{t("filter.color.clear")}</button>
      </div>
    </div>
  );
}
