import { memo } from "react";
import { showSmartMenu } from "../../app/contextMenu";
import { openSmartFolder } from "../../app/searchActions";
import { t } from "../../i18n";
import { useListView } from "../../stores/listView";
import { useSearch } from "../../stores/search";
import { useSmart } from "../../stores/smart";
import { showToast } from "../../stores/toast";

/**
 * 侧栏的智能文件夹一段（设计 10.4）：名字与计数（计数还没算出来的不显示），点一下以搜索会话打开；
 * 正在编辑（打开）的高亮；右键改名、编辑条件、删除。没有智能文件夹时整段不出现。
 * 所在素材库已不在清单里的（missing）置灰，点了只提示、不打开，右键照常可删。
 */
function SmartList() {
  const items = useSmart((s) => s.items);
  const counts = useSmart((s) => s.counts);
  const current = useSearch((s) => s.editingSmart);
  const collapsed = useListView((s) => s.sidebarCollapsed.smart);
  if (items.length === 0) return null;

  return (
    <section className="sidebar-section sidebar-smart">
      <button
        type="button"
        className="sidebar-title"
        aria-expanded={!collapsed}
        onClick={() => useListView.getState().toggleSidebarSection("smart")}
      >
        {t("sidebar.smart")}
      </button>
      {!collapsed && (
        <div className="lib-list smart-list">
          {items.map((f) => {
            const n = counts.get(f.id);
            return (
              <button
                key={f.id}
                type="button"
                className={"dir-item smart-item" + (f.id === current ? " dir-item-active" : "") + (f.missing ? " smart-item-missing" : "")}
                title={f.missing ? t("smart.missing") : undefined}
                onClick={() => {
                  if (f.missing) showToast({ text: t("smart.missing") });
                  else void openSmartFolder(f);
                }}
                onContextMenu={(e) => {
                  e.preventDefault();
                  showSmartMenu(f);
                }}
              >
                <span className="dir-name">{f.name}</span>
                {n !== undefined && <span className="dir-count">{n}</span>}
              </button>
            );
          })}
        </div>
      )}
    </section>
  );
}

export default memo(SmartList);
