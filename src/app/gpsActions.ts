import { clipboardCopyCoords, openInMaps } from "../ipc/api";
import type { FileId } from "../ipc/types";
import { t } from "../i18n";
import { showToast } from "../stores/toast";
import { errorText, quick } from "./fileOps";

/** 把这张图的拍摄坐标（十进制度）复制到剪贴板。 */
export function copyCoords(id: FileId): Promise<void> {
  return quick(() => clipboardCopyCoords(id), t("details.gps.copied"));
}

/** 在系统地图里打开这张图的拍摄位置（只有 macOS）。 */
export async function showInMaps(id: FileId): Promise<void> {
  try {
    await openInMaps(id);
  } catch {
    showToast({ text: errorText("other") });
  }
}
