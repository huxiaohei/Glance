/** 分段编码，大数组不会爆调用栈。 */
export function toBase64(bytes: Uint8Array): string {
  let out = "";
  const STEP = 0x8000 * 3; // 3 的倍数，段间不需要补 =
  for (let i = 0; i < bytes.length; i += STEP) {
    out += btoa(String.fromCharCode(...bytes.subarray(i, i + STEP)));
  }
  return out;
}
