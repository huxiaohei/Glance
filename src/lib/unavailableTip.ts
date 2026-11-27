import { t } from "../i18n";
import type { FileId, Unavailable } from "../ipc/types";

/** 编辑与批量入口置灰时的说明：这些图都没有预览图 → 说明没有预览图，否则说缺系统解码组件。 */
export function unavailableTip(unavailable: ReadonlyMap<FileId, Unavailable>, ids: Iterable<FileId>): string {
  for (const id of ids) if (unavailable.get(id) !== "noPreview") return t("codec.editTip");
  return t("psd.noPreview");
}
