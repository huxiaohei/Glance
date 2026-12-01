import { annotNote, annotRating, annotTags, libraryAdd, tagsList } from "../ipc/api";
import type { EditResult, FileId, LibError, WithToken } from "../ipc/types";
import { t, type MessageKey } from "../i18n";
import { libraryOf } from "../lib/libraryScope";
import { useCatalog } from "../stores/catalog";
import { useLibrary } from "../stores/library";
import { showToast, type ToastAction } from "../stores/toast";
import { errorText, undoLast } from "./fileOps";

/** 这张图属于当前打开目录里的某个素材库（按相对路径与 rootLibs 判断）。 */
export function inLibrary(id: FileId): boolean {
  const e = useCatalog.getState().entries.get(id);
  return e !== undefined && libraryOf(e.relPath, useLibrary.getState().rootLibs) !== null;
}

/** 把当前打开的目录登记为素材库，成功或失败都给提示条。 */
export async function addRootLibrary(): Promise<void> {
  try {
    const info = await libraryAdd({ kind: "root" });
    showToast({ text: t("library.added", { name: info.name }) });
  } catch (err) {
    const e = err as Partial<LibError> | null;
    if (e?.code === "nested") showToast({ text: t("library.err.nested", { name: e.name ?? "" }) });
    else if (e?.code) showToast({ text: t(`library.err.${e.code}` as MessageKey) });
    else showToast({ text: errorText("other") });
  }
}

/** “这个文件夹不是素材库”的提示条，带“设为素材库”。 */
export function showNotLibrary(): void {
  showToast({ text: t("annot.notLibrary"), actions: [{ label: t("annot.makeLibrary"), run: () => void addRootLibrary() }] });
}

/** 结果里没改到的部分接在 base 后面（“，N 张不在素材库里，未改”）；全部不在素材库时改为 showNotLibrary 并返回 true。 */
function reportSkipped(r: EditResult, total: number, base: string | null, actions: ToastAction[] = []): boolean {
  if (r.notInLibrary >= total && total > 0) {
    showNotLibrary();
    return true;
  }
  const parts: string[] = [];
  if (r.notInLibrary > 0) parts.push(t("annot.notInLibrarySome", { n: r.notInLibrary }));
  if (r.readOnly > 0) parts.push(t("annot.readOnlySome", { n: r.readOnly }));
  if (base === null && parts.length === 0) return false;
  const text = [base, ...parts].filter((x): x is string => x !== null).join(t("annot.sep"));
  showToast({ text, ...(actions.length > 0 ? { actions } : {}) });
  return true;
}

async function send(work: () => Promise<WithToken<EditResult>>): Promise<WithToken<EditResult> | null> {
  try {
    const r = await work();
    return r ?? null;
  } catch {
    showToast({ text: errorText("other") });
    return null;
  }
}

/** 加标签；返回撤销号（没改动且没有可续的撤销号时为 null）。只在有没改到的图时出提示条。 */
export async function addTags(ids: FileId[], tags: string[], extend?: number): Promise<number | null> {
  if (ids.length === 0 || tags.length === 0) return null;
  const r = await send(() => annotTags(ids, tags, [], extend));
  if (!r) return null;
  reportSkipped(r, ids.length, null);
  return r.token;
}

/** 去标签；同 addTags。 */
export async function removeTags(ids: FileId[], tags: string[], extend?: number): Promise<number | null> {
  if (ids.length === 0 || tags.length === 0) return null;
  const r = await send(() => annotTags(ids, [], tags, extend));
  if (!r) return null;
  reportSkipped(r, ids.length, null);
  return r.token;
}

/** 设星级（null 为清除）。提示条“已设为 N 星”/“已清除星级”，改到了就带撤销。 */
export async function setRating(ids: FileId[], rating: number | null): Promise<void> {
  if (ids.length === 0) return;
  const r = await send(() => annotRating(ids, rating));
  if (!r) return;
  const base = rating === null ? t("annot.ratingCleared") : t("annot.rated", { n: rating });
  const actions: ToastAction[] = r.done > 0 && r.token !== null ? [{ label: t("fs.undo"), run: () => void undoLast() }] : [];
  reportSkipped(r, ids.length, base, actions);
}

/** 改备注（失焦或关闭面板时提交一次）。只在出错或没改到时出提示条。 */
export async function setNote(id: FileId, note: string): Promise<void> {
  const r = await send(() => annotNote(id, note));
  if (r) reportSkipped(r, 1, null);
}

let tagsLoading = false;

/** 标签列表缓存失效（null）时向后端要一次；已在取则不重复。 */
export function ensureTags(): void {
  if (tagsLoading || useLibrary.getState().tags !== null) return;
  tagsLoading = true;
  Promise.resolve()
    .then(() => tagsList())
    .then((list) => useLibrary.getState().setTags(list ?? []))
    .catch(() => useLibrary.getState().setTags([]))
    .finally(() => {
      tagsLoading = false;
    });
}
