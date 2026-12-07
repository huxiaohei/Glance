import { libraryAdd, libraryRemove, librarySetDefault, librarySetInbox, tagDelete, tagRename } from "../ipc/api";
import type { AddTarget, LibError, NoticeCode, TagOpResult, WithToken } from "../ipc/types";
import { t, type MessageKey } from "../i18n";
import { isSearchRoot } from "../lib/rootKind";
import { useCatalog } from "../stores/catalog";
import { useLibrary } from "../stores/library";
import { showToast, type ToastAction } from "../stores/toast";
import { errorText, pickDirectory, undoToken } from "./fileOps";
import { openFolder } from "./openFolder";

const nameOf = (id: number): string => useLibrary.getState().libraries.find((l) => l.id === id)?.name ?? "";

const undoAction = (token: number): ToastAction => ({ label: t("fs.undo"), run: () => void undoToken(token) });

/** LibError 的提示文字；认不出的错误用通用失败文字。 */
export function libErrorText(err: unknown): string {
  const e = err as Partial<LibError> | null;
  if (e?.code === "nested") return t("library.err.nested", { name: (e as { name?: string }).name ?? "" });
  if (typeof e?.code === "string") return t(`library.err.${e.code}` as MessageKey);
  return errorText("other");
}

/** 登记素材库（当前根目录、目录树里的文件夹或系统对话框选的路径），成功或失败都给提示条。 */
export async function addLibrary(target: AddTarget): Promise<void> {
  // 搜索会话没有真实的根目录，后端也解析不出：当前根 / 目录树目标直接不做
  if ((target.kind === "root" || target.kind === "dir") && isSearchRoot(useCatalog.getState().root)) return;
  try {
    const info = await libraryAdd(target);
    showToast({ text: t("library.added", { name: info.name }) });
  } catch (err) {
    showToast({ text: libErrorText(err) });
  }
}

/** 系统对话框选目录 → 按路径登记（设置里的“添加素材库…”）。 */
export async function pickAndAddLibrary(): Promise<void> {
  const path = await pickDirectory();
  if (path !== null) await addLibrary({ kind: "path", path });
}

/** 取消登记（.glance 保留），提示条带撤销；后端拒绝（有没写出的改动）时给失败提示。 */
export async function removeLibrary(id: number): Promise<void> {
  const name = nameOf(id);
  let token: number | null;
  try {
    token = await libraryRemove(id);
  } catch {
    showToast({ text: errorText("other") });
    return;
  }
  if (token === null) showToast({ text: t("library.removeFailed", { name }) });
  else showToast({ text: t("library.removed"), actions: [undoAction(token)] });
}

/** 设为默认素材库（后端会在它下面建收集箱）。 */
export async function setDefaultLibrary(id: number): Promise<void> {
  try {
    await librarySetDefault(id);
    showToast({ text: t("library.defaultSet", { name: nameOf(id) }) });
  } catch {
    showToast({ text: errorText("other") });
  }
}

/** 打开素材库：LibraryInfo.path 原样交给 openFolder（与最近目录同样的路径例外）。离线的不打开。 */
export async function openLibrary(id: number): Promise<void> {
  const info = useLibrary.getState().libraries.find((l) => l.id === id);
  if (!info) return;
  if (info.state === "offline") {
    showToast({ text: t("library.offline", { name: info.name }) });
    return;
  }
  await openFolder(info.path);
}

/** 标签改名 / 删除的提示：改了几张；跳过的素材库列在后面；改到了就带撤销。 */
function reportTagOp(r: WithToken<TagOpResult>, key: "tags.renamed" | "tags.deleted"): void {
  const parts = [t(key, { n: r.done })];
  if (r.skipped.length > 0) parts.push(t("tags.skipped", { names: r.skipped.join(t("tags.nameSep")) }));
  const text = parts.join(t("annot.sep"));
  showToast(r.token !== null ? { text, actions: [undoAction(r.token)] } : { text });
}

/** 标签改名（作用于全部素材库；改成已有标签即合并）。 */
export async function renameTag(from: string, to: string): Promise<void> {
  try {
    reportTagOp(await tagRename(from, to), "tags.renamed");
  } catch {
    showToast({ text: errorText("other") });
  }
}

/** 从全部图上去掉这个标签（子标签一并去掉）。 */
export async function deleteTag(name: string): Promise<void> {
  try {
    reportTagOp(await tagDelete(name), "tags.deleted");
  } catch {
    showToast({ text: errorText("other") });
  }
}

/** 改收集箱文件夹名：成功返回后端规范后的名字（去掉首尾空白），失败返回 LibError 的代码（认不出的当作 unavailable）。 */
export async function setInboxName(name: string): Promise<{ name: string } | { code: LibError["code"] }> {
  try {
    return { name: await librarySetInbox(name) };
  } catch (err) {
    const code = (err as Partial<LibError> | null)?.code;
    return { code: typeof code === "string" ? code : "unavailable" };
  }
}

/** 后端 notice 事件的提示文字，按 LibraryInfo.name 指出是哪个素材库。 */
export function noticeText(code: NoticeCode, library: number): string {
  const name = nameOf(library);
  // 清单里还没有这个库（事件先于清单到达等）：用不带名字的说法，不出现空引号
  return name === "" ? t(`library.notice.${code}.unnamed`) : t(`library.notice.${code}`, { name });
}
