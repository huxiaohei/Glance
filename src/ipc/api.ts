import { Channel, invoke } from "@tauri-apps/api/core";
import { getVersion } from "@tauri-apps/api/app";
import { listen } from "@tauri-apps/api/event";
import { glanceUrl } from "../lib/glanceUrl";
import type { CodecKind } from "../lib/codecKind";
import type { GroupBy, SortKey } from "../lib/deriveList";
import type {
  EditOpened,
  EditParams,
  EditParamsMemory,
  PreviewResult,
  SaveMode,
  SaveReport,
  CatalogEvent,
  Conflict,
  Dest,
  DragEnd,
  FileId,
  BasketEntry,
  BatchEvent,
  BatchOp,
  BatchPlan,
  BrowseResult,
  RestoredItem,
  ImageDetails,
  ImageStatus,
  OpReport,
  PasteReport,
  PasteTarget,
  RecentEntry,
  RootInfo,
  Settings,
  ThumbEvent,
  Tier,
  UndoReport,
  DefaultAppOutcome,
  DefaultAppStatus,
  AddTarget,
  AnnotFull,
  EditResult,
  CollectorBrowser,
  CollectorInfo,
  LibraryEvent,
  LibraryInfo,
  TagInfo,
  TagOpResult,
  WithToken,
} from "./types";

function channel<T>(onEvent: (e: T) => void): Channel<T> {
  const ch = new Channel<T>();
  ch.onmessage = onEvent;
  return ch;
}

export function openPath(
  path: string,
  recursive: boolean,
  seq: number,
  restore: boolean,
  onEvent: (e: CatalogEvent) => void,
): Promise<RootInfo> {
  return invoke<RootInfo>("open_path", { path, recursive, seq, restore, onEvent: channel(onEvent) });
}

export function thumbsSubscribe(onEvent: (e: ThumbEvent) => void): Promise<void> {
  return invoke<void>("thumbs_subscribe", { onEvent: channel(onEvent) });
}

export function thumbsWant(consumer: string, ids: FileId[], tier: Tier): Promise<{ id: FileId; v: string }[]> {
  return invoke<{ id: FileId; v: string }[]>("thumbs_want", { consumer, ids, tier });
}

export function imageDetails(id: FileId): Promise<ImageDetails> {
  return invoke<ImageDetails>("image_details", { id });
}

export function imageStatus(id: FileId): Promise<ImageStatus> {
  return invoke<ImageStatus>("image_status", { id });
}

export function basketCheck(ids: FileId[]): Promise<(BasketEntry | null)[]> {
  return invoke<(BasketEntry | null)[]>("basket_check", { ids });
}

export function batchPlan(ids: FileId[], op: BatchOp): Promise<BatchPlan> {
  return invoke<BatchPlan>("batch_plan", { ids, op });
}

/** 开始批量压缩 / 转格式，返回任务号；失败时以 BatchError 拒绝。 */
export function batchStart(ids: FileId[], params: EditParams, onEvent: (e: BatchEvent) => void): Promise<number> {
  return invoke<number>("batch_start", { ids, params, onEvent: channel(onEvent) });
}

export function batchCancel(job: number): Promise<void> {
  return invoke<void>("batch_cancel", { job });
}

export function basketSave(ids: FileId[]): Promise<void> {
  return invoke<void>("basket_save", { ids });
}

export function browseDir(path: string): Promise<BrowseResult> {
  return invoke<BrowseResult>("browse_dir", { path });
}

export function basketRestore(): Promise<RestoredItem[]> {
  return invoke<RestoredItem[]>("basket_restore");
}

export function fsTrash(ids: FileId[]): Promise<OpReport> {
  return invoke<OpReport>("fs_trash", { ids });
}

export function fsRename(id: FileId, name: string): Promise<OpReport> {
  return invoke<OpReport>("fs_rename", { id, name });
}

export function fsMove(ids: FileId[], dest: Dest, conflict: Conflict, extend?: number): Promise<OpReport> {
  return invoke<OpReport>("fs_move", { ids, dest, conflict, extend: extend ?? null });
}

export function fsCopy(ids: FileId[], dest: Dest, conflict: Conflict, extend?: number): Promise<OpReport> {
  return invoke<OpReport>("fs_copy", { ids, dest, conflict, extend: extend ?? null });
}

export function fsUndo(): Promise<UndoReport> {
  return invoke<UndoReport>("fs_undo");
}

/** 只撤销带这个号的那一步；当前步骤已不是它时后端什么也不做：日志里还有别的步骤返回 superseded，日志已空返回 kind 为 null、superseded 为假（前端提示“没有可撤销的”）。 */
export function fsUndoToken(token: number): Promise<UndoReport> {
  return invoke<UndoReport>("fs_undo_token", { token });
}

export function fsRecentTargets(): Promise<string[]> {
  return invoke<string[]>("fs_recent_targets");
}

/** 粘贴剪贴板里的图片或文件；失败时以错误码字符串拒绝。 */
export function paste(target: PasteTarget, stamp: string): Promise<PasteReport> {
  return invoke<PasteReport>("paste", { target, stamp });
}

/** 启动页的粘贴：剪贴板里是文件夹则打开它。 */
export function pasteOpen(): Promise<"opened" | "image" | "none"> {
  return invoke<"opened" | "image" | "none">("paste_open");
}

/** 后端失败时以错误码字符串（如 "tooLarge"）拒绝。 */
export function clipboardCopyImage(id: FileId): Promise<void> {
  return invoke<void>("clipboard_copy_image", { id });
}

export function clipboardCopyCoords(id: FileId): Promise<void> {
  return invoke<void>("clipboard_copy_coords", { id });
}

export function openInMaps(id: FileId): Promise<void> {
  return invoke<void>("open_in_maps", { id });
}

export function clipboardCopyPaths(ids: FileId[]): Promise<void> {
  return invoke<void>("clipboard_copy_paths", { ids });
}

/** 把这些文件拖出窗口，交给系统拖拽，结束时调用 onEnd。macOS 上拖拽发起后就兑现；
 *  Windows 上要到松手后才兑现，可能晚于 onEnd —— 不要依赖两者的先后。
 *  失败时以错误码字符串（如 "notFound"）拒绝。 */
export function dragOut(ids: FileId[], onEnd: (r: DragEnd) => void): Promise<void> {
  return invoke<void>("drag_out", { ids, onEnd: channel(onEnd) });
}

export function reveal(id: FileId): Promise<void> {
  return invoke<void>("reveal", { id });
}

/** 打开系统商店里缺少的解码组件的页面；只收种类，地址写死在后端。仅 Windows 有效，其他平台被拒绝。 */
/** Glance 是不是系统里图片的默认打开方式。 */
export function defaultAppStatus(): Promise<DefaultAppStatus> {
  return invoke<DefaultAppStatus>("default_app_status");
}

/** 设为默认：macOS 直接设好（done），Windows 打开系统设置（settings），或失败（failed）。 */
export function defaultAppSet(): Promise<DefaultAppOutcome> {
  return invoke<DefaultAppOutcome>("default_app_set");
}

export function openCodecHelp(kind: CodecKind): Promise<void> {
  return invoke<void>("open_codec_help", { kind });
}

export function settingsGet(): Promise<Settings> {
  return invoke<Settings>("settings_get");
}

export function settingsSet(settings: Settings): Promise<void> {
  return invoke<void>("settings_set", { settings });
}

export function recentsList(): Promise<RecentEntry[]> {
  return invoke<RecentEntry[]>("recents_list");
}

export function recentsPin(path: string, pinned: boolean): Promise<RecentEntry[]> {
  return invoke<RecentEntry[]>("recents_pin", { path, pinned });
}

export function recentsRemove(path: string): Promise<RecentEntry[]> {
  return invoke<RecentEntry[]>("recents_remove", { path });
}

/** 汇报当前根目录的浏览状态；generation 与后端当前会话不符时后端忽略。 */
export function recentsNote(note: {
  generation: number;
  count: number;
  first: FileId[];
  last: FileId | null;
  sort: SortKey;
  includeSubdirs: boolean;
  groupBy: GroupBy;
}): Promise<void> {
  return invoke<void>("recents_note", note);
}

/** 取走并清除最近一条待处理的打开请求（路径）；没有则为 null。 */
export function takeOpenRequest(): Promise<string | null> {
  return invoke<string | null>("take_open_request");
}

/** 后端记下新的打开请求时触发（无内容）；返回取消监听的函数。 */
export function onOpenRequest(handler: () => void): Promise<() => void> {
  return listen("open_request", () => handler());
}

/** 检查新版本：有则返回版本号，没有、关闭了或调试构建返回 null（是否检查由后端判断）。 */
export function updateCheck(): Promise<string | null> {
  return invoke<string | null>("update_check");
}

/** 下载并安装待更新的版本，成功后应用重启；失败时拒绝（`updateFailed`），再调一次可重试。 */
export function updateInstall(): Promise<void> {
  return invoke<void>("update_install");
}

/** 当前应用版本号。 */
export function appVersion(): Promise<string> {
  return getVersion();
}

/** 打开编辑会话；动图等不可编辑的拒绝为 EditError 字符串。 */
export function editOpen(id: FileId): Promise<EditOpened> {
  return invoke<EditOpened>("edit_open", { id });
}

/** 请求一次预览；被更新的请求取代或会话已关时为 null。 */
export function editPreview(session: number, rev: number, params: EditParams, full: boolean): Promise<PreviewResult | null> {
  return invoke<PreviewResult | null>("edit_preview", { session, rev, params, full });
}

export function editClose(session: number): Promise<void> {
  return invoke<void>("edit_close", { session });
}

/** 保存编辑结果；另存的路径来自系统存储对话框，原样传入。 */
export function editSave(session: number, params: EditParams, mode: SaveMode): Promise<SaveReport> {
  return invoke<SaveReport>("edit_save", { session, params, mode });
}

export function editParamsGet(): Promise<EditParamsMemory> {
  return invoke<EditParamsMemory>("edit_params_get");
}

export function editParamsSet(p: EditParamsMemory): Promise<void> {
  return invoke<void>("edit_params_set", { p });
}

/** 预览结果的图片地址（只含会话号与版本号）。 */
export function editResultUrl(session: number, rev: number): string {
  return glanceUrl(`edit/${session}/${rev}`);
}

/** 取源图（转正后）一个像素的颜色；越界为 "invalid"。 */
export function editPick(session: number, x: number, y: number): Promise<[number, number, number]> {
  return invoke<[number, number, number]>("edit_pick", { session, x, y });
}

/** 裁剪页显示的转正源图地址。 */
export function editSourceUrl(session: number): string {
  return glanceUrl(`edit/${session}/source`);
}

// ---- 素材库与标注 ----
export function libraryList(): Promise<LibraryInfo[]> {
  return invoke<LibraryInfo[]>("library_list");
}
/** 失败时 reject 的值是 LibError。 */
export function libraryAdd(target: AddTarget): Promise<LibraryInfo> {
  return invoke<LibraryInfo>("library_add", { target });
}
/** 返回撤销号；库不存在时为 null。 */
export function libraryRemove(id: number): Promise<number | null> {
  return invoke<number | null>("library_remove", { id });
}
export function librarySetDefault(id: number): Promise<void> {
  return invoke<void>("library_set_default", { id });
}
/** 收集箱文件夹名（没定过时按界面语言给默认名）。 */
export function libraryInbox(): Promise<string> {
  return invoke<string>("library_inbox");
}
/** 改收集箱文件夹名；返回去掉首尾空白后的名字，不合法时以 LibError（invalidName）拒绝。 */
export function librarySetInbox(name: string): Promise<string> {
  return invoke<string>("library_set_inbox", { name });
}
export function annotGet(id: FileId): Promise<AnnotFull | null> {
  return invoke<AnnotFull | null>("annot_get", { id });
}
/** extend：沿用并追加到这个撤销号（加标签弹层合成一步撤销）。 */
export function annotTags(ids: FileId[], add: string[], remove: string[], extend?: number): Promise<WithToken<EditResult>> {
  return invoke<WithToken<EditResult>>("annot_tags", { ids, add, remove, extend: extend ?? null });
}
export function annotRating(ids: FileId[], rating: number | null): Promise<WithToken<EditResult>> {
  return invoke<WithToken<EditResult>>("annot_rating", { ids, rating });
}
export function annotNote(id: FileId, note: string): Promise<WithToken<EditResult>> {
  return invoke<WithToken<EditResult>>("annot_note", { id, note });
}
export function tagsList(library?: number): Promise<TagInfo[]> {
  return invoke<TagInfo[]>("tags_list", { library: library ?? null });
}
export function tagRename(from: string, to: string): Promise<WithToken<TagOpResult>> {
  return invoke<WithToken<TagOpResult>>("tag_rename", { from, to });
}
export function tagDelete(name: string): Promise<WithToken<TagOpResult>> {
  return invoke<WithToken<TagOpResult>>("tag_delete", { name });
}
export function libraryPoke(): Promise<void> {
  return invoke<void>("library_poke");
}
/** 打开了返回真；没有来源或系统打不开返回假。 */
export function annotOpenSource(id: FileId): Promise<boolean> {
  return invoke<boolean>("annot_open_source", { id });
}
export function onLibraryEvent(handler: (e: LibraryEvent) => void): Promise<() => void> {
  return listen<LibraryEvent>("library", (ev) => handler(ev.payload));
}

export function collectorStatus(): Promise<CollectorInfo> {
  return invoke<CollectorInfo>("collector_status");
}
export function collectorRepair(): Promise<CollectorInfo> {
  return invoke<CollectorInfo>("collector_repair");
}
export function collectorOpenStore(browser: CollectorBrowser): Promise<void> {
  return invoke<void>("collector_open_store", { browser });
}
export function inboxUnread(): Promise<number> {
  return invoke<number>("inbox_unread");
}
export function inboxSeen(): Promise<void> {
  return invoke<void>("inbox_seen");
}
export function libraryOpenInbox(): Promise<boolean> {
  return invoke<boolean>("library_open_inbox");
}
