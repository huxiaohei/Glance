import { memo, useEffect, useMemo, useState } from "react";
import { ensureTags } from "../../app/annotActions";
import { t } from "../../i18n";
import { tagsList } from "../../ipc/api";
import type { TagInfo } from "../../ipc/types";
import { isSearchRoot } from "../../lib/rootKind";
import { defaultScope, setCond } from "../../lib/searchQuery";
import { tagKey } from "../../lib/tagSuggest";
import { useCatalog } from "../../stores/catalog";
import { useLibrary } from "../../stores/library";
import { useListView } from "../../stores/listView";
import { useSearch } from "../../stores/search";
import { useTagManager } from "../../stores/tagManager";

/** 侧栏标签一段显示的个数（设计 10.4）。 */
export const SIDEBAR_TAGS = 8;

/** 在当前查询上加这个标签条件（已有则不重复），范围按默认；查询订阅随即进入搜索会话。 */
function searchTag(name: string): void {
  const s = useSearch.getState();
  const { rootLibs } = useLibrary.getState();
  const scope = defaultScope(useCatalog.getState().root, rootLibs);
  const cur = s.query.tags;
  const names = cur && "names" in cur ? cur.names : [];
  if (names.some((n) => tagKey(n) === tagKey(name))) return;
  const mode = cur && "names" in cur ? cur.mode : "all";
  s.setQuery(setCond({ ...s.query, scope }, { tags: { names: [...names, name], mode } }));
}

/**
 * 侧栏的标签一段（设计 10.4）：计数最多的 8 个，点一下按标签搜索；末行“全部标签…”打开标签管理。
 */
function TagList() {
  const globalTags = useLibrary((s) => s.tags);
  const rootLibs = useLibrary((s) => s.rootLibs);
  const rev = useLibrary((s) => s.tagsRev);
  const inSearch = useCatalog((s) => isSearchRoot(s.root));
  const collapsed = useListView((s) => s.sidebarCollapsed.tags);
  // 根只属于一个库（且不是搜索会话）时取这个库自己的标签，放在本地状态里，不动 TagManager 共用的全局缓存
  const libId = !inSearch && rootLibs.length === 1 ? rootLibs[0].id : null;
  const [local, setLocal] = useState<{ id: number; tags: TagInfo[] } | null>(null);
  useEffect(() => {
    if (libId === null) return;
    let live = true;
    Promise.resolve()
      .then(() => tagsList(libId))
      .then((tags) => live && setLocal({ id: libId, tags: tags ?? [] }))
      .catch(() => live && setLocal({ id: libId, tags: [] }));
    return () => {
      live = false;
    };
  }, [libId, rev]);
  useEffect(() => {
    if (libId === null) ensureTags();
  }, [libId, globalTags]);
  const all = libId !== null ? (local?.id === libId ? local.tags : null) : globalTags;
  const top = useMemo(
    () => [...(all ?? [])].sort((a, b) => b.count - a.count || a.name.localeCompare(b.name)).slice(0, SIDEBAR_TAGS),
    [all],
  );

  return (
    <section className="sidebar-section sidebar-tags">
      <button
        type="button"
        className="sidebar-title"
        aria-expanded={!collapsed}
        onClick={() => useListView.getState().toggleSidebarSection("tags")}
      >
        {t("sidebar.tags")}
      </button>
      {!collapsed && (
        <div className="lib-list tag-list">
          {top.map((x) => (
            <button key={x.name} type="button" className="dir-item tag-row" title={x.name} onClick={() => searchTag(x.name)}>
              <span className="dir-name">{x.name}</span>
              <span className="dir-count">{x.count}</span>
            </button>
          ))}
          <button type="button" className="dir-item tag-all" onClick={() => useTagManager.getState().show()}>
            <span className="dir-name">{t("sidebar.allTags")}</span>
          </button>
        </div>
      )}
    </section>
  );
}

export default memo(TagList);
