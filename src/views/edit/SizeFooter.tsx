import { t } from "../../i18n";
import { formatBytes } from "../../lib/formatBytes";
import { tabUnsupported, cropUnchanged, useEditUi } from "../../stores/editUi";
import { FORMAT_LABEL } from "./ConvertTab";

/**
 * 面板底部的体积对比：`原 格式 · 大小 → 新 格式 · （约）大小`；裁剪页两侧前面加 `宽×高`。压缩时加“节省 xx%”；
 * 结果比原图大时（压缩、转格式都算）标“变大 xx%”，整行加 is-larger。全尺寸结果到达前大小带“约”；
 * 去背景的拖动预览用快速 PNG 编码，体积与保存时差得远，全尺寸结果到达前只显示“计算中”。
 * 裁剪页没改（整图）时不算结果：结果侧显示原尺寸与“—”。批量模式下其后加一行“将处理 N 张，跳过 M 张”。
 */
export default function SizeFooter() {
  const plan = useEditUi((s) => s.batch?.plan ?? null);
  return (
    <>
      <SizeRow />
      {plan && (
        <p className="edit-note edit-batch-counts">
          {t("edit.batch.counts", { n: plan.process.length, m: plan.skipped.length })}
        </p>
      )}
    </>
  );
}

/** 当前这张的体积对比（批量模式下是“预览这张”的效果）。 */
function SizeRow() {
  const opened = useEditUi((s) => s.opened);
  const result = useEditUi((s) => s.result);
  const tab = useEditUi((s) => s.tab);
  const unsupported = useEditUi(tabUnsupported);
  const cropSame = useEditUi(cropUnchanged);
  if (!opened) return null;

  // 裁剪与 SVG 转格式：尺寸会变，两侧前面都带宽×高
  const crop = tab === "crop" || (tab === "convert" && opened.srcFormat === "svg");
  const src = `${crop ? `${opened.width}×${opened.height} · ` : ""}${FORMAT_LABEL[opened.srcFormat]} · ${formatBytes(opened.fileSize)}`;
  const r = unsupported || cropSame || (tab === "removeBg" && result?.approx) ? null : result;
  let out = cropSame ? `${opened.width}×${opened.height} · —` : t("edit.size.computing");
  let delta: string | null = null;
  let larger = false;
  if (r) {
    const size = formatBytes(r.bytes);
    out = `${crop ? `${r.width}×${r.height} · ` : ""}${FORMAT_LABEL[r.format]} · ${r.approx ? t("edit.size.approx", { size }) : size}`;
    const old = opened.fileSize;
    if (old > 0 && r.bytes > old) {
      larger = true;
      delta = t("edit.size.larger", { pct: Math.round((r.bytes / old - 1) * 100) });
    } else if (old > 0 && tab === "compress") {
      delta = t("edit.size.saved", { pct: Math.round((1 - r.bytes / old) * 100) });
    }
  }

  return (
    <div className={`edit-size${larger ? " is-larger" : ""}`}>
      <span className="edit-size-src">{src}</span>
      <span className="edit-size-arrow" aria-hidden="true">→</span>
      <span className="edit-size-out">{out}</span>
      {delta !== null && <span className="edit-size-delta">{delta}</span>}
    </div>
  );
}
