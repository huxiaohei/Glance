import type { EditTab, SrcFormat } from "../ipc/types";

/**
 * 各源格式能用哪些编辑页签（设计 §4.7 的表，后端有对应的同一张表）；能否覆盖原图以后端给的 `overwriteAllowed` 为准。
 * 逐项列出每种格式、不设默认分支：新增格式时这里编译不过，逼着补表。
 */
export function tabAvailable(f: SrcFormat, tab: EditTab): boolean {
  switch (f) {
    case "png":
    case "jpeg":
    case "webp":
      return true;
    case "gif":
    case "bmp":
    case "heif":
    case "avif":
    case "tga":
    case "tiff":
      return tab !== "compress";
    case "svg":
    case "psd":
      return tab === "convert";
  }
}

/** 不能压缩的扩展名（小写，不带点）：批量压缩的网格入口据此置灰。 */
const NO_COMPRESS_EXTS: ReadonlySet<string> = new Set([
  "gif", "bmp", "heic", "heif", "avif", "svg", "tga", "tif", "tiff", "psd",
]);

/** 名字都是不可压缩格式才为真；空列表为假。混选时这些图由后端跳过。 */
export function allNoCompressNames(names: readonly string[]): boolean {
  return (
    names.length > 0 &&
    names.every((n) => {
      const dot = n.lastIndexOf(".");
      return dot > 0 && NO_COMPRESS_EXTS.has(n.slice(dot + 1).toLowerCase());
    })
  );
}
