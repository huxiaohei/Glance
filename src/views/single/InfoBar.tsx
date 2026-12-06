import { useSingleEntry, useSingleList } from "../../app/singleSource";
import type { FileId } from "../../ipc/types";
import { hasSize } from "../../lib/deriveList";
import { formatBytes } from "../../lib/formatBytes";
import { editHints, singleHints } from "../../lib/keyHints";
import { useBasket } from "../../stores/basket";
import { isEditing, useEditUi } from "../../stores/editUi";
import { useSettings } from "../../stores/settings";
import { t } from "../../i18n";
import { isScaledDown } from "../../lib/scaledDown";
import { useStageNatural } from "./Stage";
import KeyHints from "../common/KeyHints";
import { useInLibrary } from "./useAnnotFull";

/** 格式标签：扩展名大写，jpeg 显示为 JPG，heif 显示为 HEIC，tif 显示为 TIFF；没有扩展名返回 null。 */
function formatLabel(name: string): string | null {
  const i = name.lastIndexOf(".");
  if (i < 0 || i === name.length - 1) return null;
  const ext = name.slice(i + 1).toUpperCase();
  if (ext === "JPEG") return "JPG";
  if (ext === "HEIF") return "HEIC";
  return ext === "TIF" ? "TIFF" : ext;
}

/** 单张视图底部常驻信息条：文件名、宽 × 高（画面上的图被缩小时注明）、大小、格式，快捷键提示，右侧 序号 / 总数。 */
export default function InfoBar({ id }: { id: FileId }) {
  const entry = useSingleEntry(id);
  const list = useSingleList();
  const index = list.ids.indexOf(id);
  const format = entry ? formatLabel(entry.name) : null;
  const showHints = useSettings((s) => s.settings.showKeyHints);
  const basket = useBasket((s) => s.order.length);
  const editing = useEditUi(isEditing);
  const batch = useEditUi((s) => s.batch !== null);
  // 能按住看原图：会话已打开且不在裁剪页（与面板里的按钮同条件）
  const original = useEditUi((s) => s.opened !== null && s.tab !== "crop");
  const inBasket = useBasket((s) => s.order.includes(id));
  const inLibrary = useInLibrary(id);
  // 显示通道把长边超过上限的 HEIC / AVIF 缩小后给出：画面上的图长边比原图短
  const naturalW = useStageNatural((s) => (s.id === id ? s.w : 0));
  const naturalH = useStageNatural((s) => (s.id === id ? s.h : 0));
  const scaled = entry ? isScaledDown(entry, naturalW, naturalH) : false;

  return (
    <div className="single-infobar">
      {entry && (
        <>
          <span className="info-name" title={entry.name}>
            {entry.name}
          </span>
          {hasSize(entry) && (
            <span className="info-dims">{`${entry.width} × ${entry.height}`}</span>
          )}
          {scaled && <span className="info-scaled">{t("single.scaled")}</span>}
          <span className="info-size">{formatBytes(entry.size)}</span>
          {format && <span className="info-format">{format}</span>}
        </>
      )}
      {showHints && <KeyHints hints={editing ? editHints({ batch, original }) : singleHints({ currentInBasket: inBasket, basket, inLibrary })} />}
      {index >= 0 && <span className="info-index">{`${index + 1} / ${list.ids.length}`}</span>}
    </div>
  );
}
