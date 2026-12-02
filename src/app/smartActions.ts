import { t } from "../i18n";
import { smartDelete, smartRename, smartSave, smartUpdate } from "../ipc/api";
import type { SearchQuery, SmartFolder } from "../ipc/types";
import { canSaveSmart, saveScope } from "../lib/smartScope";
import { useCatalog } from "../stores/catalog";
import { useLibrary } from "../stores/library";
import { useSearch } from "../stores/search";
import { showToast } from "../stores/toast";
import { askConfirm } from "../views/common/ConfirmPrompt";
import { askName } from "../views/common/NamePrompt";
import { openSmartFolder } from "./searchActions";

/** 名字超长（后端以 "badName" 拒绝）给专门的提示，其余一律“操作失败”。 */
function fail(err: unknown): void {
  showToast({ text: err === "badName" ? t("smart.badName") : t("smart.failed") });
}

/** 当前查询换成可保存的范围（文件夹范围换成 lib + dir）；不能保存（含带相似条件）返回 null。 */
function savableQuery(): SearchQuery | null {
  const q = useSearch.getState().query;
  const { rootLibs, libraries } = useLibrary.getState();
  const root = useCatalog.getState().root;
  if (!canSaveSmart(q, root, rootLibs)) return null;
  const scope = saveScope(q.scope, root, rootLibs, libraries);
  return scope ? { ...q, scope } : null;
}

/** 筛选条“保存为智能文件夹”：问名字，把当前查询存下来，并记为正在编辑（之后筛选条出现“更新”）。 */
export async function saveSmart(): Promise<void> {
  const query = savableQuery();
  if (!query) return;
  const name = await askName({ title: t("smart.saveTitle"), confirm: t("smart.save") });
  if (name === null) return;
  try {
    const f = await smartSave(name.trim(), query);
    useSearch.getState().setEditingSmart(f.id);
    showToast({ text: t("smart.saved", { name: f.name }) });
  } catch (err) {
    fail(err);
  }
}

/** 筛选条“更新”：用当前查询覆盖正在编辑的智能文件夹。 */
export async function updateSmart(): Promise<void> {
  const id = useSearch.getState().editingSmart;
  const query = savableQuery();
  if (id === null || !query) return;
  try {
    await smartUpdate(id, query);
    showToast({ text: t("smart.updated") });
  } catch (err) {
    fail(err);
  }
}

export async function renameSmart(f: SmartFolder): Promise<void> {
  const name = await askName({ title: t("smart.renameTitle"), confirm: t("smart.rename"), initial: f.name });
  if (name === null || name.trim() === f.name) return;
  try {
    await smartRename(f.id, name.trim());
  } catch (err) {
    fail(err);
  }
}

/** 删除要确认，不能撤销（设计 10.4）。 */
export async function deleteSmart(f: SmartFolder): Promise<void> {
  const ok = await askConfirm({
    title: t("smart.deleteTitle", { name: f.name }),
    body: t("smart.deleteBody"),
    confirm: t("smart.delete"),
  });
  if (!ok) return;
  try {
    await smartDelete(f.id);
    if (useSearch.getState().editingSmart === f.id) useSearch.getState().setEditingSmart(null);
  } catch (err) {
    fail(err);
  }
}

/** “编辑条件”：打开它并让筛选条露出来（点开就已记为正在编辑，筛选条出现“更新”）。所在库已不在时只提示。 */
export async function editSmart(f: SmartFolder): Promise<void> {
  if (f.missing) {
    showToast({ text: t("smart.missing") });
    return;
  }
  await openSmartFolder(f);
  useSearch.getState().openBar();
}
