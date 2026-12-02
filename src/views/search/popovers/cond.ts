import { useEffect, useState } from "react";
import { searchFacets } from "../../../ipc/api";
import type { Facets, SearchQuery } from "../../../ipc/types";
import { isSearchRoot } from "../../../lib/rootKind";
import { setCond } from "../../../lib/searchQuery";
import { useCatalog } from "../../../stores/catalog";
import { useLibrary } from "../../../stores/library";
import { useSearch } from "../../../stores/search";

/** 合并一个条件改动并写进查询（查询订阅随之重查）；始终基于最新的查询，不用渲染时的旧值。 */
export function update(patch: Partial<SearchQuery>): void {
  const s = useSearch.getState();
  s.setQuery(setCond(s.query, patch));
}

/** 当前范围涉及素材库：根在（或含）素材库里，或是搜索会话。不涉及时标签、星级、来源相关项都不出现。 */
export function useHasLibrary(): boolean {
  const rootLibs = useLibrary((s) => s.rootLibs);
  const root = useCatalog((s) => s.root);
  return rootLibs.length > 0 || isSearchRoot(root);
}

/**
 * 打开弹层时取一次选项与计数：查询里去掉本弹层负责的维度，别的条件照旧，
 * 这样已选的项和没选的项都有计数。取不到时返回 null（弹层按没有选项处理）。
 */
export function useFacets(without: (q: SearchQuery) => SearchQuery): Facets | null {
  const generation = useCatalog((s) => s.root?.generation);
  const [facets, setFacets] = useState<Facets | null>(null);
  useEffect(() => {
    if (generation === undefined) return;
    let alive = true;
    const q = without(useSearch.getState().query);
    Promise.resolve()
      .then(() => searchFacets(q, generation))
      .then((f) => alive && setFacets(f ?? null))
      .catch(() => {});
    return () => {
      alive = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [generation]);
  return facets;
}

/** 列表里切换一项：有就去掉、没有就加到末尾。 */
export function toggled<T>(list: T[] | undefined, v: T): T[] {
  const cur = list ?? [];
  return cur.includes(v) ? cur.filter((x) => x !== v) : [...cur, v];
}
