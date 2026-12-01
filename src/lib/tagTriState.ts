import type { AnnotBrief, FileId } from "../ipc/types";
import { tagKey } from "./tagSuggest";

/** 一组图的标签与勾选状态：每张都有为 all，部分有为 some。按键比较（大小写、全角折叠），显示第一次出现的写法，按出现顺序。 */
export function tagStates(ids: FileId[], map: ReadonlyMap<FileId, AnnotBrief>): { name: string; state: "all" | "some" }[] {
  const seen = new Map<string, { name: string; count: number }>();
  for (const id of ids) {
    const keys = new Set<string>();
    for (const tag of map.get(id)?.tags ?? []) {
      const k = tagKey(tag);
      if (keys.has(k)) continue;
      keys.add(k);
      const cur = seen.get(k);
      if (cur) cur.count++;
      else seen.set(k, { name: tag, count: 1 });
    }
  }
  return [...seen.values()].map(({ name, count }) => ({ name, state: count === ids.length ? "all" : "some" }));
}
