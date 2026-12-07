import { t } from "../i18n";
import { fsMkdir, fsOpenSubdir, fsRenameDir, fsTrashDir } from "../ipc/api";
import type { DirOpOk, FsErrorCode } from "../ipc/types";
import { dirGuard } from "../lib/dirGuard";
import { lastSegment } from "../lib/lastSegment";
import { useCatalog } from "../stores/catalog";
import { useLibrary } from "../stores/library";
import { useListView } from "../stores/listView";
import { showToast } from "../stores/toast";
import { askConfirm } from "../views/common/ConfirmPrompt";
import { call, codeOf, errorText, undoToken } from "./fileOps";

/** 目录被守卫拒绝时的说明（素材库、里面有素材库、收集箱）；认不出原因时按素材库说 */
export function guardText(dir: string): string {
  const { rootLibs, rootInboxRel } = useLibrary.getState();
  const g = dirGuard(dir, rootLibs, rootInboxRel) ?? "library";
  return t(`dir.guard.${g}`);
}

/** 目录操作的错误文字：exists 说“同名文件夹”，notAllowed 说守卫原因 */
export function dirErrorText(code: FsErrorCode, dir: string): string {
  if (code === "exists") return t("fs.err.existsDir");
  if (code === "notAllowed") return guardText(dir);
  return errorText(code);
}

/** 带撤销的提示 */
function toastWithUndo(text: string, token: number | null): void {
  showToast({ text, ...(token !== null ? { actions: [{ label: t("fs.undo"), run: () => void undoToken(token) }] } : {}) });
}

/** 与其他文件操作互斥地调用；调用抛出的是错误码字符串，包成值返回，免得 call 把它们都变成“操作失败”。 */
async function run(busy: string, work: () => Promise<DirOpOk>): Promise<{ ok: DirOpOk } | { err: FsErrorCode } | null> {
  return call(busy, async () => {
    try {
      return { ok: await work() };
    } catch (err) {
      return { err: codeOf(err) };
    }
  });
}

/** 在 parent 下新建 name。成功返回 null（并选中新目录、提示可撤销）；失败返回错误码供编辑行就地显示。 */
export async function createDir(parent: string, name: string): Promise<FsErrorCode | null> {
  const r = await run(t("dir.busy.mkdir"), () => fsMkdir(parent, name));
  if (r === null) return "other";
  if ("err" in r) return r.err;
  useCatalog.getState().addDirs([r.ok.dir]);
  useListView.getState().setDirFilter(r.ok.dir);
  toastWithUndo(t("dir.created", { name: lastSegment(r.ok.dir) }), r.ok.token);
  return null;
}

/** 把 dir 改名为 name。成功返回 null；筛选在它之内时跟着换前缀。 */
export async function renameDir(dir: string, name: string): Promise<FsErrorCode | null> {
  // 改名的事件常先于应答到达、已让筛选跟过去：按调用前的筛选换前缀
  const before = useListView.getState().dirFilter;
  const r = await run(t("dir.busy.rename"), () => fsRenameDir(dir, name));
  if (r === null) return "other";
  if ("err" in r) return r.err;
  // 应答先到时本地先换名，免得在事件到达前筛选指向“不存在”的目录被清掉
  useCatalog.getState().renameDirs(dir, r.ok.dir);
  if (before !== null && (before === dir || before.startsWith(dir + "/"))) {
    useListView.getState().setDirFilter(r.ok.dir + before.slice(dir.length));
  }
  toastWithUndo(t("dir.renamed", { name: lastSegment(r.ok.dir) }), r.ok.token);
  return null;
}

/**
 * 把 dir 移到废纸篓；里面有图（imageCount > 0）或张数未知（null）先确认。
 * 没有图片（0）时不确认，但请后端核对确实是空的（系统生成的 .DS_Store 等不算）；
 * 里面其实有别的文件（notEmpty）时按“全部内容”确认，确认后不带核对再删。
 */
export async function trashDir(dir: string, imageCount: number | null): Promise<void> {
  const name = lastSegment(dir);
  const confirm = (n: number | null) =>
    askConfirm({
      title: t("dir.trash.confirmTitle"),
      body: n === null ? t("dir.trash.confirmBodyUnknown", { name }) : t("dir.trash.confirmBody", { name, n }),
      confirm: t("dir.trash.confirm"),
    });
  if (imageCount !== 0 && !(await confirm(imageCount))) return;
  let r = await run(t("fs.busy.trash"), () => fsTrashDir(dir, imageCount === 0));
  if (r !== null && "err" in r && r.err === "notEmpty") {
    if (!(await confirm(null))) return;
    r = await run(t("fs.busy.trash"), () => fsTrashDir(dir, false));
  }
  if (r === null) return;
  if ("err" in r) {
    showToast({ text: dirErrorText(r.err, dir) });
    return;
  }
  const { dirFilter, setDirFilter } = useListView.getState();
  if (dirFilter !== null && (dirFilter === dir || dirFilter.startsWith(dir + "/"))) setDirFilter(null);
  toastWithUndo(t("dir.trashed", { name }), r.ok.token);
}

/** 非递归时点目录行：在新的目录会话里打开这个子目录。 */
export async function openSubdir(dir: string): Promise<void> {
  try {
    await fsOpenSubdir(dir);
  } catch (err) {
    showToast({ text: dirErrorText(codeOf(err), dir) });
  }
}
