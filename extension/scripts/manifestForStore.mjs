// 商店包的 manifest：去掉开发用的 key（商店自己分配扩展 ID）。
export function manifestForStore(text) {
  const obj = JSON.parse(text);
  if (!("key" in obj)) return text;
  delete obj.key;
  return JSON.stringify(obj, null, 2) + (text.endsWith("\n") ? "\n" : "");
}
