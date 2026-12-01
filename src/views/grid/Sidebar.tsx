import { memo } from "react";
import type { DirNode } from "../../lib/deriveList";
import { useListView } from "../../stores/listView";
import DirTree from "./DirTree";
import LibraryList from "./LibraryList";

interface Props { nodes: DirNode[]; total: number }

/** 网格左侧的侧栏：素材库一段在上，目录树一段在下（设计 12.2）。隐藏目录树（treeVisible）时整个侧栏不出现。
 *  外层保留 dir-tree 类名：拖拽判断“指针在侧栏上”靠它。 */
function Sidebar({ nodes, total }: Props) {
  const visible = useListView((s) => s.treeVisible);
  if (!visible) return null;
  return (
    <aside className="dir-tree sidebar">
      <LibraryList />
      <DirTree nodes={nodes} total={total} />
    </aside>
  );
}

export default memo(Sidebar);
