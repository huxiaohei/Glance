/** 搜索框把“聚焦并全选”登记在这里；命令（Mod+F）经它聚焦，不直接碰 DOM。返回注销函数。 */
let focuser: (() => void) | null = null;

export function registerSearchFocus(fn: () => void): () => void {
  focuser = fn;
  return () => {
    if (focuser === fn) focuser = null;
  };
}

export function focusSearchBox(): void {
  focuser?.();
}
