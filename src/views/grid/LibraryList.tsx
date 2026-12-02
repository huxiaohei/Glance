import { memo } from "react";
import { showLibraryMenu } from "../../app/contextMenu";
import { addLibrary, openLibrary, removeLibrary } from "../../app/libraryActions";
import { t } from "../../i18n";
import { isSearchRoot } from "../../lib/rootKind";
import { useCatalog } from "../../stores/catalog";
import { useCollector } from "../../stores/collector";
import { useLibrary } from "../../stores/library";
import { useListView } from "../../stores/listView";

/**
 * 侧栏的素材库一段（设计 12.2）：每项名字与张数，点一下打开；离线的置灰（aria-disabled）、可移除；
 * 右键“设为默认”“移除素材库”；当前打开的根目录所在的库高亮。没有素材库时只有一行“＋ 设为素材库”（作用于当前根目录）。
 */
function LibraryList() {
  const libraries = useLibrary((s) => s.libraries);
  const current = useLibrary((s) => s.rootLibs.find((r) => r.rel === "")?.id ?? null);
  const inbox = useCollector((s) => s.inbox);
  const inSearch = useCatalog((s) => isSearchRoot(s.root));
  const hasDefault = libraries.some((l) => l.isDefault);
  const collapsed = useListView((s) => s.sidebarCollapsed.libraries);

  return (
    <section className="sidebar-section sidebar-libs">
      <button
        type="button"
        className="sidebar-title"
        aria-expanded={!collapsed}
        onClick={() => useListView.getState().toggleSidebarSection("libraries")}
      >
        {t("sidebar.libraries")}
      </button>
      {!collapsed && (
        <div className="lib-list">
          {hasDefault && (
            <div className="lib-row">
              <button
                type="button"
                className="dir-item lib-inbox"
                onClick={() => void useCollector.getState().openInbox()}
              >
                <span className="dir-name">{t("sidebar.inbox")}</span>
                {inbox > 0 && (
                  <span className="lib-inbox-badge">
                    <span className="lib-inbox-dot" aria-hidden="true" />
                    <span className="dir-count">{inbox}</span>
                  </span>
                )}
              </button>
            </div>
          )}
          {libraries.length === 0 ? (inSearch ? null : (
            <button type="button" className="dir-item lib-add" onClick={() => void addLibrary({ kind: "root" })}>
              <span className="dir-name">{t("sidebar.addLibrary")}</span>
            </button>
          )) : (
            libraries.map((lib) => {
              const offline = lib.state === "offline";
              return (
                <div key={lib.id} className={offline ? "lib-row lib-offline" : "lib-row"}>
                  <button
                    type="button"
                    className={"dir-item lib-item" + (lib.id === current ? " dir-item-active" : "")}
                    aria-disabled={offline || undefined}
                    title={offline ? t("sidebar.offlineTitle", { path: lib.path }) : lib.path}
                    onClick={() => {
                      if (!offline) void openLibrary(lib.id);
                    }}
                    onContextMenu={(e) => {
                      e.preventDefault();
                      showLibraryMenu(lib);
                    }}
                  >
                    <span className="dir-name">{lib.name}</span>
                    {lib.count !== null && <span className="dir-count">{lib.count}</span>}
                  </button>
                  {offline && (
                    <button
                      type="button"
                      className="lib-remove"
                      aria-label={t("sidebar.removeOffline", { name: lib.name })}
                      onClick={() => void removeLibrary(lib.id)}
                    >
                      {t("sidebar.remove")}
                    </button>
                  )}
                </div>
              );
            })
          )}
        </div>
      )}
    </section>
  );
}

export default memo(LibraryList);
