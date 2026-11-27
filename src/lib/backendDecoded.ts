/**
 * 由后端解码后再显示的格式（HEIC / HEIF / AVIF 走系统解码，SVG / TGA / TIFF / PSD 走内置解码）：按扩展名认。
 * 这里按扩展名是有意的：真正怎么解码由后端按内容决定，这里只用于界面上的提示；改了扩展名的文件
 * 只是少了“已缩小显示”提示与 SVG 放大后的锐利图块，照样能看。
 */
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
