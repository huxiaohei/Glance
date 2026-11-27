import { useMemo, useState } from "react";
import { t } from "../../i18n";
import type { OutFormat, SrcFormat, SvgSize } from "../../ipc/types";
import { useCatalog } from "../../stores/catalog";
import { useEditUi } from "../../stores/editUi";
import { QualitySlider } from "./CompressTab";

/** 格式名是专有名词，不翻译。 */
export const FORMAT_LABEL: Record<SrcFormat, string> = {
  png: "PNG", jpeg: "JPG", webp: "WebP", gif: "GIF", bmp: "BMP", heif: "HEIC", avif: "AVIF", svg: "SVG", tga: "TGA", tiff: "TIFF", psd: "PSD",
};

const FORMATS: OutFormat[] = ["png", "jpeg", "webp"];
const WHITE: [number, number, number] = [255, 255, 255];
const BLACK: [number, number, number] = [0, 0, 0];

const same = (a: readonly number[], b: readonly number[]) => a.every((v, i) => v === b[i]);
const toHex = (rgb: readonly number[]) => `#${rgb.map((v) => v.toString(16).padStart(2, "0")).join("")}`;
function fromHex(hex: string): [number, number, number] | null {
  const m = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(hex);
  return m ? [parseInt(m[1], 16), parseInt(m[2], 16), parseInt(m[3], 16)] : null;
}

const SCALES = [1, 2, 3, 4] as const;
const LONG_EDGE_MAX = 16384;

/** 自定义长边输入：输入中允许空和非法值，整数才写进参数，超过上限夹到 16384 并把输入框改成夹后的值；失焦后显示回有效值。 */
function LongEdgeInput({ value }: { value: number }) {
  const [text, setText] = useState<string | null>(null);
  return (
    <input
      type="number"
      className="edit-number"
      aria-label={t("edit.convert.svgSize")}
      min={1}
      max={LONG_EDGE_MAX}
      step={1}
      value={text ?? String(value)}
      onChange={(e) => {
        const raw = e.target.value;
        const n = Number(raw);
        if (raw !== "" && Number.isInteger(n) && n >= 1) {
          const px = Math.min(LONG_EDGE_MAX, n);
          setText(String(px));
          useEditUi.getState().patch("convert", { svgSize: { kind: "longEdge", px } });
        } else {
          setText(raw);
        }
      }}
      onBlur={() => setText(null)}
    />
  );
}

/** SVG 的输出尺寸：1× 到 4× 的倍率（按声明尺寸）或自定义长边。 */
function SvgSizeRow({ size, width, height }: { size: SvgSize; width: number; height: number }) {
  const patch = useEditUi.getState().patch;
  const custom = size.kind === "longEdge";
  return (
    <div className="edit-row" role="radiogroup" aria-label={t("edit.convert.svgSize")}>
      <span className="edit-label">{t("edit.convert.svgSize")}</span>
      <div className="edit-choices">
        {SCALES.map((scale) => (
          <label key={scale} className="edit-choice">
            <input
              type="radio"
              name="edit-svg-size"
              checked={size.kind === "scale" && size.scale === scale}
              onChange={() => patch("convert", { svgSize: { kind: "scale", scale } })}
            />
            {`${scale}×`}
          </label>
        ))}
        <label className="edit-choice">
          <input
            type="radio"
            name="edit-svg-size"
            checked={custom}
            onChange={() => {
              if (!custom) patch("convert", { svgSize: { kind: "longEdge", px: Math.min(LONG_EDGE_MAX, Math.max(width, height, 1)) } });
            }}
          />
          {t("edit.convert.custom")}
        </label>
        {custom && <LongEdgeInput value={size.px} />}
      </div>
    </div>
  );
}

/** 批量模式且选中的图里有 `.svg`（按名字）。 */
function useBatchHasSvg(): boolean {
  const ids = useEditUi((s) => s.batch?.ids ?? null);
  const entries = useCatalog((s) => s.entries);
  return useMemo(
    () => ids !== null && ids.some((id) => entries.get(id)?.name.toLowerCase().endsWith(".svg") === true),
    [ids, entries],
  );
}

/** 转格式页：目标格式、质量（PNG 时禁用）；SVG 多一行输出尺寸；目标为 JPG 且原图有透明通道时出现背景填充色。 */
export default function ConvertTab() {
  const v = useEditUi((s) => s.convert);
  const hasAlpha = useEditUi((s) => s.opened?.hasAlpha === true);
  const opened = useEditUi((s) => s.opened);
  // 批量模式：选中的图里有 SVG 就显示（整批共用一个输出尺寸），不只看当前预览的这张
  const batchHasSvg = useBatchHasSvg();
  const showSvg = opened?.srcFormat === "svg" || batchHasSvg;
  const patch = useEditUi.getState().patch;
  const custom = !same(v.fill, WHITE) && !same(v.fill, BLACK);

  return (
    <div className="edit-tab-body">
      <div className="edit-row" role="radiogroup" aria-label={t("edit.format")}>
        <span className="edit-label">{t("edit.format")}</span>
        <div className="edit-choices">
          {FORMATS.map((f) => (
            <label key={f} className="edit-choice">
              <input type="radio" name="edit-format" checked={v.format === f} onChange={() => patch("convert", { format: f })} />
              {FORMAT_LABEL[f]}
            </label>
          ))}
        </div>
      </div>
      {showSvg && <SvgSizeRow size={v.svgSize} width={opened?.width ?? 1} height={opened?.height ?? 1} />}
      <QualitySlider value={v.quality} disabled={v.format === "png"} onChange={(quality) => patch("convert", { quality })} />
      {v.format === "jpeg" && hasAlpha && (
        <div className="edit-row" role="radiogroup" aria-label={t("edit.fill")}>
          <span className="edit-label">{t("edit.fill")}</span>
          <div className="edit-choices">
            <label className="edit-choice">
              <input type="radio" name="edit-fill" checked={same(v.fill, WHITE)} onChange={() => patch("convert", { fill: WHITE })} />
              {t("edit.fill.white")}
            </label>
            <label className="edit-choice">
              <input type="radio" name="edit-fill" checked={same(v.fill, BLACK)} onChange={() => patch("convert", { fill: BLACK })} />
              {t("edit.fill.black")}
            </label>
            <label className={`edit-choice edit-custom${custom ? " is-active" : ""}`} title={t("edit.fill.custom")}>
              <input
                type="color"
                aria-label={t("edit.fill.custom")}
                value={toHex(v.fill)}
                onChange={(e) => {
                  const rgb = fromHex(e.target.value);
                  if (rgb) patch("convert", { fill: rgb });
                }}
              />
            </label>
          </div>
        </div>
      )}
    </div>
  );
}
