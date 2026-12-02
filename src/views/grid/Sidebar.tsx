import { memo } from "react";
import type { DirNode } from "../../lib/deriveList";
import { useListView } from "../../stores/listView";
import DirTree from "./DirTree";
import { useLibrary } from "../../stores/library";
import { useCatalog } from "../../stores/catalog";
import { isSearchRoot } from "../../lib/rootKind";
import LibraryList from "./LibraryList";
import SmartList from "./SmartList";
import TagList from "./TagList";

interface Props { nodes: DirNode[]; total: number }

/** 网格左侧的侧栏：素材库在上，其后是智能文件夹与标签（根涉及素材库时），目录树在最下（设计 12.2、10.4）。隐藏目录树（treeVisible）时整个侧栏不出现。
 *  外层保留 dir-tree 类名：拖拽判断“指针在侧栏上”靠它。 */
function Sidebar({ nodes, total }: Props) {
  const visible = useListView((s) => s.treeVisible);
  // 智能文件夹与标签两段只在根涉及素材库（根在库里，或是搜索会话）时出现（需求 7.2）
  const hasRootLibs = useLibrary((s) => s.rootLibs.length > 0);
  const inSearch = useCatalog((s) => isSearchRoot(s.root));
  const involvesLibrary = hasRootLibs || inSearch;
  if (!visible) return null;
  return (
    <aside className="dir-tree sidebar">
      <LibraryList />
      {involvesLibrary && <SmartList />}
      {involvesLibrary && <TagList />}
      <DirTree nodes={nodes} total={total} />
    </aside>
  );
}

export default memo(Sidebar);
