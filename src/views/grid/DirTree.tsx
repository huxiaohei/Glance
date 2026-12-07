import { Fragment, memo, useEffect, useRef } from "react";
import { showDirMenu } from "../../app/contextMenu";
import { createDir, openSubdir, renameDir } from "../../app/dirOps";
import { transferTo } from "../../app/fileOps";
import { IS_MAC } from "../../app/keys";
import { t } from "../../i18n";
import type { FsErrorCode } from "../../ipc/types";
import type { DirNode } from "../../lib/deriveList";
import { isSearchRoot } from "../../lib/rootKind";
import { useCatalog } from "../../stores/catalog";
import { useDirEdit, startNewDir, startRenameDir, stopDirEdit } from "../../stores/dirEdit";
import { NEW_DIR_TARGET, useDrag } from "../../stores/drag";
import { useListView } from "../../stores/listView";
import DirEditRow from "./DirEditRow";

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
  const recursive = useCatalog((s) => s.root?.recursive ?? true);
  const dragging = useDrag((s) => s.count > 0);
  const edit = useDirEdit((s) => s.edit);
  const generation = useCatalog((s) => s.root?.generation);

  // 编辑行不跨会话留存：换根、进搜索会话、编辑的目标目录不在树里了都收起
  const lastGeneration = useRef(generation);
  useEffect(() => {
    const changed = lastGeneration.current !== generation;
    lastGeneration.current = generation;
    if (edit === null) return;
    const dir = edit.kind === "new" ? edit.parent : edit.dir;
    if (changed || virtual || (dir !== "" && !nodes.some((n) => n.dir === dir))) stopDirEdit();
  }, [edit, generation, virtual, nodes]);
  // 新建文件夹成功后把选中的新行滚到可见：新行要等目录事件或乐观加入后才进树，进树那一次滚一下
  const listRef = useRef<HTMLDivElement>(null);
  const revealNew = useRef<string | null>(null); // 待滚到的新目录（提交前按后端同样的规则拼出）
  useEffect(() => {
    const want = revealNew.current;
    if (want === null || filter !== want) return;
    const row = [...(listRef.current?.querySelectorAll<HTMLElement>(".dir-item-active") ?? [])].find((el) => el.title === want);
    if (!row) return;
    revealNew.current = null;
    row.scrollIntoView?.({ block: "nearest" });
  }, [filter, nodes]);
  // 非递归会话只读了根的第一层：子目录的张数不可知，显示 0 会被误读为空，一律不显示
  const showCounts = virtual || recursive;
  const dropAttr = (dir: string) => (virtual ? {} : { "data-drop-dir": dir });
  const select = (dir: string | null) => useListView.getState().setDirFilter(dir);
  // 非递归会话里点子目录是打开那个子目录，不是筛选
  const pick = (dir: string) => (!virtual && !recursive ? void openSubdir(dir) : select(dir));
  const commitNew = async (name: string): Promise<FsErrorCode | null> => {
    if (edit?.kind !== "new") return null;
    const { parent, then } = edit;
    if (then) {
      await transferTo(then.copy ? "copy" : "move", { kind: "newChild", parent, name }, { ids: then.ids, names: then.names });
      stopDirEdit();
      return null;
    }
    revealNew.current = parent === "" ? name : `${parent}/${name}`;
    const code = await createDir(parent, name);
    if (code === null) stopDirEdit();
    else revealNew.current = null;
    return code;
  };
  const commitRename = (dir: string, oldName: string) => async (name: string): Promise<FsErrorCode | null> => {
    if (name === oldName) {
      stopDirEdit();
      return null;
    }
    const code = await renameDir(dir, name);
    if (code === null) stopDirEdit();
    return code;
  };
  const newRow = (parent: string, depth: number) => (
    <DirEditRow key="new" initial={t("dir.new.default")} depth={depth} errorDir={parent} onCommit={commitNew} onCancel={stopDirEdit} />
  );
  const onMenu = (rel: string) => (e: React.MouseEvent) => {
    e.preventDefault();
    if (!virtual) showDirMenu(rel);
  };

  return (
    <section className={collapsed ? "sidebar-section" : "sidebar-section sidebar-grow"}>
      <div className="dir-tree-head">
        <button
          type="button"
          className="sidebar-title dir-tree-title"
          aria-expanded={!collapsed}
          onClick={() => useListView.getState().toggleSidebarSection("tree")}
        >
          {t("tree.title")}
        </button>
        {!virtual && (
          <button
            type="button"
            className="dir-tree-add"
            aria-label={t("tree.newDir")}
            title={`${t("tree.newDir")} (${IS_MAC ? "⌘⇧N" : "Ctrl+Shift+N"})`}
            onClick={() => startNewDir()}
          >
            +
          </button>
        )}
      </div>
      {!collapsed && (
        <div className="dir-tree-list" ref={listRef}>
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
          {!virtual && edit?.kind === "new" && edit.parent === "" && newRow(edit.parent, 0)}
          {nodes.map((n) =>
            edit?.kind === "rename" && edit.dir === n.dir ? (
              <DirEditRow
                key={n.dir}
                initial={n.name}
                depth={n.depth}
                errorDir={n.dir}
                onCommit={commitRename(n.dir, n.name)}
                onCancel={stopDirEdit}
              />
            ) : (
              <Fragment key={n.dir}>
                <button
                  type="button"
                  className={itemClass(filter === n.dir, dropTarget === n.dir)}
                  {...dropAttr(n.dir)}
                  style={{ paddingLeft: `calc(var(--sidebar-indent) + ${n.depth * 16}px)` }}
                  title={n.dir}
                  onClick={() => pick(n.dir)}
                  onDoubleClick={() => !virtual && startRenameDir(n.dir)}
                  onContextMenu={onMenu(n.dir)}
                >
                  <span className="dir-name">{n.name}</span>
                  {showCounts && <span className={n.total === 0 ? "dir-count dir-count-zero" : "dir-count"}>{n.total}</span>}
                </button>
                {edit?.kind === "new" && edit.parent === n.dir && newRow(n.dir, n.depth + 1)}
              </Fragment>
            ),
          )}
          {!virtual && dragging && (
            <div data-drop-new className={"dir-drop-new" + (dropTarget === NEW_DIR_TARGET ? " dir-item-drop" : "")}>
              {t("tree.dropNew")}
            </div>
          )}
        </div>
      )}
    </section>
  );
}

export default memo(DirTree);
