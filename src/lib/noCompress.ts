import type { SrcFormat } from "../ipc/types";

/** 这种源格式不能压缩（压缩页只显示说明，批量压缩跳过）；新读入的 SVG / TGA / TIFF / PSD 后端也一律拒绝压缩。独立成纯函数，编辑状态与保存都用它。 */
export function noCompress(f: SrcFormat): boolean {
  return f !== "png" && f !== "jpeg" && f !== "webp";
}
