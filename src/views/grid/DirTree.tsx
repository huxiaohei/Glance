import { memo } from "react";
import { showDirMenu } from "../../app/contextMenu";
import { t } from "../../i18n";
import type { DirNode } from "../../lib/deriveList";
import { isSearchRoot } from "../../lib/rootKind";
import { useCatalog } from "../../stores/catalog";
import { useDrag } from "../../stores/drag";
import { useListView } from "../../stores/listView";

interface Props { nodes: DirNode[]; total: number }

/** 行的类名：当前筛选的目录加 dir-item-active，拖拽的有效落点加 dir-item-drop。 */
const itemClass = (active: boolean, drop: boolean) =>
  "dir-item" + (active ? " dir-item-active" : "") + (drop ? " dir-item-drop" : "");

/** 侧栏的目录树一段：标题可折叠（记在 listView），行上右键是“设为素材库”。 */
function DirTree({ nodes, total }: Props) {
  const filter = useListView((s) => s.dirFilter);
  const collapsed = useListView((s) => s.sidebarCollapsed.tree);
  const dropTarget = useDrag((s) => s.target); // 拖拽中的有效落点（相对目录，"" 为根目录）
  // 搜索会话里目录树只用来筛选：不是拖放移动的目标，也没有“设为素材库”
  const virtual = useCatalog((s) => isSearchRoot(s.root));
  const dropAttr = (dir: string) => (virtual ? {} : { "data-drop-dir": dir });
  const select = (dir: string | null) => useListView.getState().setDirFilter(dir);
  const onMenu = (rel: string) => (e: React.MouseEvent) => {
    e.preventDefault();
    if (!virtual) showDirMenu(rel);
  };

  return (
    <section className={collapsed ? "sidebar-section" : "sidebar-section sidebar-grow"}>
      <button
        type="button"
        className="sidebar-title dir-tree-title"
        aria-expanded={!collapsed}
        onClick={() => useListView.getState().toggleSidebarSection("tree")}
      >
        {t("tree.title")}
      </button>
      {!collapsed && (
        <div className="dir-tree-list">
          <button
            type="button"
            className={itemClass(filter === null, dropTarget === "")}
            {...dropAttr("")}
            onClick={() => select(null)}
            onContextMenu={onMenu("")}
          >
            <span className="dir-name">{t("tree.all")}</span>
            <span className="dir-count">{total}</span>
          </button>
          {nodes.map((n) => (
            <button
              key={n.dir}
              type="button"
              className={itemClass(filter === n.dir, dropTarget === n.dir)}
              {...dropAttr(n.dir)}
              style={{ paddingLeft: `calc(var(--sidebar-indent) + ${n.depth * 16}px)` }}
              title={n.dir}
              onClick={() => select(n.dir)}
              onContextMenu={onMenu(n.dir)}
            >
              <span className="dir-name">{n.name}</span>
              <span className={n.total === 0 ? "dir-count dir-count-zero" : "dir-count"}>{n.total}</span>
            </button>
          ))}
        </div>
      )}
    </section>
  );
}

export default memo(DirTree);
