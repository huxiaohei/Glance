import { create, type StoreApi, type UseBoundStore } from "zustand";
import type { FileId } from "../ipc/types";
import { dirGuard } from "../lib/dirGuard";
import { isSearchRoot } from "../lib/rootKind";
import { useCatalog } from "./catalog";
import { useLibrary } from "./library";
import { useListView } from "./listView";

/** 目录树里正在原地编辑的行：new 是在 parent 下新建（then：新建后把这几张图移 / 复制进去），rename 是改名。 */
export type DirEdit =
  | null
  | { kind: "new"; parent: string; then?: { copy: boolean; ids: FileId[]; names: Map<FileId, string> } }
  | { kind: "rename"; dir: string };

export const useDirEdit: UseBoundStore<StoreApi<{ edit: DirEdit }>> = create<{ edit: DirEdit }>(() => ({ edit: null }));

/** 目录树要可见才看得到编辑行：隐藏了侧栏、折叠了目录一段都先展开 */
function revealTree(): void {
  const lv = useListView.getState();
  if (!lv.treeVisible) lv.toggleTree();
  if (lv.sidebarCollapsed.tree) lv.toggleSidebarSection("tree");
}

/** 在 parent 下开始新建（缺省取当前筛选的目录，没有筛选就是根）。没有目录会话与搜索会话里不做事。 */
export function startNewDir(parent?: string, then?: { copy: boolean; ids: FileId[]; names: Map<FileId, string> }): void {
  const root = useCatalog.getState().root;
  if (!root || isSearchRoot(root)) return;
  revealTree();
  useDirEdit.setState({ edit: { kind: "new", parent: parent ?? useListView.getState().dirFilter ?? "", ...(then ? { then } : {}) } });
}

/** 开始给 dir 改名；根、素材库、收集箱等被守卫的目录不做事。 */
export function startRenameDir(dir: string): void {
  const root = useCatalog.getState().root;
  if (!root || isSearchRoot(root)) return;
  const { rootLibs, rootInboxRel } = useLibrary.getState();
  if (dirGuard(dir, rootLibs, rootInboxRel) !== null) return;
  useDirEdit.setState({ edit: { kind: "rename", dir } });
}

export function stopDirEdit(): void {
  if (useDirEdit.getState().edit !== null) useDirEdit.setState({ edit: null });
}
