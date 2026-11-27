/** 由后端解码后再显示的格式（HEIC / HEIF / AVIF 走系统解码，SVG / TGA / TIFF / PSD 走内置解码）：按扩展名认。 */
export function backendDecoded(name: string): boolean {
  const dot = name.lastIndexOf(".");
  if (dot <= 0) return false;
  switch (name.slice(dot + 1).toLowerCase()) {
    case "heic":
    case "heif":
    case "avif":
    case "svg":
    case "tga":
    case "tif":
    case "tiff":
    case "psd":
      return true;
    default:
      return false;
  }
}
