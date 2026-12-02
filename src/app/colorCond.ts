import type { ColorCond } from "../ipc/types";
import { setCond } from "../lib/searchQuery";
import { useSearch } from "../stores/search";

export const MAX_COLORS = 3;
export const DEFAULT_CLOSENESS = 0.5;
export const DEFAULT_MIN_SHARE = 0.1;

/**
 * 写一个颜色条件并返回它的下标：index 指向已有的颜色就改它（合并 patch），否则追加到末尾（已有 3 个时不追加，返回 null）。
 * 始终基于最新的查询；缺的接近程度与占比用默认值。
 */
export function writeColor(index: number | null, patch: Partial<ColorCond>): number | null {
  const s = useSearch.getState();
  const cur = s.query.colors ?? [];
  if (index !== null && index < cur.length) {
    const colors = cur.map((c, i) => (i === index ? { ...c, ...patch } : c));
    s.setQuery(setCond(s.query, { colors }));
    return index;
  }
  if (cur.length >= MAX_COLORS || !patch.target) return null;
  const next: ColorCond = { closeness: DEFAULT_CLOSENESS, minShare: DEFAULT_MIN_SHARE, ...patch, target: patch.target };
  s.setQuery(setCond(s.query, { colors: [...cur, next] }));
  return cur.length;
}
