import { t } from "../i18n";
import { paste, pasteOpen } from "../ipc/api";
import type { FileId, PasteReport, PasteTarget } from "../ipc/types";
import { isSearchRoot } from "../lib/rootKind";
import { pasteStamp } from "../lib/pasteStamp";
import { useCatalog } from "../stores/catalog";
import { useListView } from "../stores/listView";
import { topView } from "../stores/nav";
import { useSettings } from "../stores/settings";
import { showToast, type ToastAction, type ToastSpec } from "../stores/toast";
import { activeView } from "./commands";
import { call, codeOf, errorText, pickDirectory, undoToken } from "./fileOps";
import { singleSource } from "./singleSource";

type Outcome = { ok: PasteReport } | { err: string };
type PasteView = "grid" | "single";

/** 起始页、网格、来源为文件夹的单张视图可以粘贴；对比、编辑、篮 / 选中来源的单张不行。
 *  设置对话框打开时也不行：useKeyboard 在设置打开的分支里会拦下命中的 Mod 组合键，不挡的话文字框里的粘贴会被吞掉。 */
export function canPaste(): boolean {
  if (useSettings.getState().open) return false;
  // 搜索会话没有可写入的目录
  if (isSearchRoot(useCatalog.getState().root)) return false;
  const view = activeView();
  return view === "start" || view === "grid" || (view === "single" && singleSource() === "folder");
}

/** 粘贴成功后的跟随回调（Task 9 登记）：只保留一个，后登记的覆盖先登记的。 */
let followFn: (ids: FileId[], view: PasteView) => void = () => {};
export function onPasted(fn: (ids: FileId[], view: PasteView) => void): void {
  followFn = fn;
}

const SAVE_ELSEWHERE = new Set(["readOnly", "diskFull", "denied"]);

function doneText(n: number, ignored: number): string {
  const head = n === 1 ? t("paste.done.one", { n }) : t("paste.done.many", { n });
  return head + ignoredText(ignored);
}

function ignoredText(m: number): string {
  if (m <= 0) return "";
  return m === 1 ? t("paste.ignored.one", { m }) : t("paste.ignored.many", { m });
}

/** 按设计 5.6 的表把一次粘贴的结果变成提示条。 */
export function pasteToast(r: Outcome, h: { undo(token: number): void; elsewhere(): void }): ToastSpec {
  const elsewhere: ToastAction = { label: t("paste.elsewhere"), run: h.elsewhere };
  if ("err" in r) {
    const code = codeOf(r.err);
    if (code === "tooLarge") return { text: t("paste.tooLarge") };
    return { text: errorText(code), ...(SAVE_ELSEWHERE.has(code) ? { actions: [elsewhere] } : {}) };
  }
  const p = r.ok;
  const n = p.ids.length;
  if (n > 0) {
    const details = p.failed.map((f) => t("fs.detailLine", { name: f.name, reason: errorText(f.code) }));
    return {
      text: doneText(n, p.ignored),
      ...(p.token !== null ? { actions: [{ label: t("fs.undo"), run: () => h.undo(p.token!) }] } : {}),
      ...(details.length > 0 ? { details } : {}),
    };
  }
  if (p.failed.length > 0) {
    const code = p.failed[0].code;
    return { text: errorText(code), ...(SAVE_ELSEWHERE.has(code) ? { actions: [elsewhere] } : {}) };
  }
  return { text: t("paste.none") + ignoredText(p.ignored) };
}

async function run(target: PasteTarget, view: PasteView): Promise<void> {
  // 拒绝要先接成值：call 会把被拒绝的 Promise 一律变成“操作失败”
  const out = await call<Outcome>(t("paste.busy"), () =>
    paste(target, pasteStamp(new Date())).then(
      (r): Outcome => ({ ok: r }),
      (e): Outcome => ({ err: codeOf(e) }),
    ),
  );
  if (!out) return;
  showToast(pasteToast(out, { undo: (token) => void undoToken(token), elsewhere: () => void pasteElsewhere(view) }));
  if ("ok" in out && out.ok.ids.length > 0 && !out.ok.outside) followFn(out.ok.ids, view);
}

/** 提示条上的“另存到其他位置…”：选目录后以 path 目标再粘贴一次。 */
async function pasteElsewhere(view: PasteView): Promise<void> {
  const path = await pickDirectory();
  if (path === null) return;
  await run({ kind: "path", path }, view);
}

async function pasteOnStart(): Promise<void> {
  let r: "opened" | "image" | "none";
  try {
    r = await pasteOpen();
  } catch (e) {
    showToast({ text: errorText(codeOf(e)) });
    return;
  }
  if (r === "image") showToast({ text: t("paste.needFolder") });
  else if (r === "none") showToast({ text: t("paste.none") });
}

/** Cmd/Ctrl+V：按当前视图粘贴剪贴板里的图片或文件。 */
export async function pasteClipboard(): Promise<void> {
  const view = activeView();
  if (view === "start") return pasteOnStart();
  if (view === "grid") return run({ kind: "dir", dir: useListView.getState().dirFilter ?? "" }, "grid");
  if (view === "single") {
    const top = topView();
    if (top.kind === "single") return run({ kind: "beside", id: top.id }, "single");
  }
}
