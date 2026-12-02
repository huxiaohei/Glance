import type { GroupBy, SortKey } from "../lib/deriveList";

export type FileId = number;
export type Tier = 320 | 640;

export interface BasketEntry {
  id: FileId;
  name: string;
  dirName: string;
  size: number;
  mtimeMs: number;
  w: number | null;
  h: number | null;
}
export interface RestoredItem {
  id: FileId;
  name: string;
  dirName: string;
  entry: BasketEntry | null;
}
export interface BrowseEntry { id: FileId; name: string; size: number; mtimeMs: number }
export interface BrowseResult { name: string; entries: BrowseEntry[] }
export interface WireEntry { id: FileId; relPath: string; size: number; mtimeMs: number }

export type CatalogEvent =
  | { type: "batch"; generation: number; entries: WireEntry[] }
  | { type: "done"; generation: number; total: number }
  | { type: "dims"; generation: number; items: { id: FileId; w?: number; h?: number; shot?: number }[] }
  | { type: "metaProgress"; generation: number; done: number; total: number; finished: boolean }
  | { type: "removed"; generation: number; ids: FileId[] }
  | { type: "renamed"; generation: number; items: { id: FileId; relPath: string }[] }
  | { type: "watchFailed"; generation: number }
  | { type: "rootGone"; generation: number };

export interface RootInfo { generation: number; path: string; name: string; recursive: boolean; focus: FileId | null }

export type OpenErrorCode = "notFound" | "notAnImage" | "unreadable";

export type ThumbEvent =
  | { type: "ready"; id: FileId; tier: Tier; v: string }
  | { type: "broken"; id: FileId }
  /** 不能显示，带原因。 */
  | { type: "unavailable"; id: FileId; reason: Unavailable };

/** 不能显示的原因：noCodec 本机缺系统解码组件；noPreview 文件本身没有预览图（没有合成图的 PSD）。 */
export type Unavailable = "noCodec" | "noPreview";

/** 原图加载失败后问到的原因：ok 说明其实能读（之前的失败是一时的）。 */
export type ImageStatus = "ok" | "noCodec" | "noPreview" | "broken";

export interface ExifItem {
  key: "make" | "model" | "lens" | "dateTime" | "exposure" | "fNumber" | "iso" | "focalLength";
  value: string;
}

/** 拍摄位置：coords 与 altitude 都是后端排好版的显示文字。 */
export interface GpsInfo { coords: string; altitude: string | null }

/** 图片详情。path 只用于显示（“前端只见 FileId”的明确例外），不得拿它访问文件。 */

export interface ImageDetails {
  path: string;
  mtimeMs: number;
  color: "RGB" | "RGBA" | "Gray" | "GrayA" | "Indexed" | "CMYK" | "Duotone" | "Bitmap" | "Lab" | "Multichannel" | null;
  bitDepth: number | null;
  hasAlpha: boolean | null;
  dpi: [number, number] | null;
  animated: boolean;
  /** SVG：没有像素意义上的位深与 DPI。 */
  vector: boolean;
  /** TIFF 第一页之后还有页（只显示第一页）。 */
  multiPage: boolean;
  exif: ExifItem[];
  /** 拍摄位置；没有或无效为 null。 */
  gps: GpsInfo | null;
  /** AI 生图信息；没有时缺省。 */
  ai?: { tool: "webui" | "comfyui"; prompt: string; negative?: string | null };
}

export type FsErrorCode = "notFound" | "exists" | "invalidName" | "readOnly" | "diskFull" | "denied"
  | "restoreDenied" | "notInTrash" | "tooLarge" | "notAllowed" | "other";
export type OpKind = "trash" | "rename" | "move" | "copy" | "edit" | "batch" | "paste" | "annotate" | "collect";
export type PasteTarget = { kind: "dir"; dir: string } | { kind: "beside"; id: FileId } | { kind: "path"; path: string };
export interface PasteReport {
  source: "files" | "image" | "none";
  ids: FileId[];
  ignored: number;
  failed: { name: string; code: FsErrorCode }[];
  token: number | null;
  outside: boolean;
}
/** 文件操作的结果。dest 是移动 / 复制的目标目录，只用于显示。 */
export interface OpReport { kind: OpKind; done: FileId[]; failed: { id: FileId; code: FsErrorCode }[]; token: number | null; dest: string | null }
export type Dest =
  | { kind: "path"; path: string }
  | { kind: "newChild"; name: string }
  | { kind: "dir"; dir: string };
export type Conflict = "skip" | "keepBoth";
/** 撤销失败的一步：name 只是文件名（最后一级），不是路径 */
export interface UndoFailure { name: string; code: FsErrorCode }
export interface UndoReport { kind: OpKind | null; done: number; failed: UndoFailure[]; superseded: boolean }

export type Theme = "dark" | "light" | "system";
export type Language = "system" | "zh-CN" | "en";
export type WheelAction = "zoom" | "switch";
export type CompareBackground = "dark" | "light" | "checker";

export interface Settings {
  theme: Theme;
  language: Language;
  includeSubdirs: boolean;
  defaultSort: SortKey;
  loopAtEnd: boolean;
  wheel: WheelAction;
  checkUpdates: boolean;
  /** 对比视图每排张数，2 到 8 */
  compareColumns: number;
  compareSyncOnEnter: boolean;
  compareBackground: CompareBackground;
  /** 底部按当前状态给出的快捷键提示 */
  showKeyHints: boolean;
  /** 编辑面板的默认保存方式 */
  editSaveMode: "copy" | "overwrite";
  /** 批量压缩 / 转格式的输出子目录名 */
  batchOutputDir: string;
  /** 不是默认看图工具时在启动页提示设为默认 */
  defaultAppTip: boolean;
}

/** 最近目录的一项。path 只用于显示和原样传回 open_path / recents_pin / recents_remove（“前端只见 FileId”的明确例外）。
 *  thumbs 是缩略图缓存键，用 thumbKeyUrl 拼地址；count、sort、includeSubdirs、groupBy 在从未汇报过时为 null。 */
export interface RecentEntry {
  path: string;
  name: string;
  count: number | null;
  thumbs: string[];
  pinned: boolean;
  exists: boolean;
  sort: SortKey | null;
  includeSubdirs: boolean | null;
  groupBy: GroupBy | null;
}

/** 拖出窗口的系统拖拽结束结果。 */
export type DragEnd = "dropped" | "cancelled";

// ---- 编辑（压缩与转格式）----
export type SrcFormat = "png" | "jpeg" | "webp" | "gif" | "bmp" | "heif" | "avif" | "svg" | "tga" | "tiff" | "psd";
export type OutFormat = "png" | "jpeg" | "webp";
export type PngMode = "lossy" | "lossless";
export type EditTab = "compress" | "crop" | "removeBg" | "convert";
export type EditError = "notFound" | "animated" | "tooLarge" | "decode" | "unsupported" | "noSession" | "encode" | "invalid" | "noCodec" | "notAllowed";
/** SVG 输出尺寸：按 100% 的整数倍，或长边等于给定像素（1..=16384）。 */
export type SvgSize = { kind: "scale"; scale: 1 | 2 | 3 | 4 } | { kind: "longEdge"; px: number };
export type EditParams =
  | { op: "compress"; quality: number; maxEdge: number | null; pngMode: PngMode }
  | { op: "convert"; format: OutFormat; quality: number; fill: [number, number, number]; svgSize: SvgSize }
  | { op: "crop"; rect: CropRect; quarterTurns: 0 | 1 | 2 | 3; flipH: boolean; flipV: boolean }
  | { op: "removeBg"; mode: "alpha"; threshold: number; below: boolean }
  | { op: "removeBg"; mode: "color"; color: [number, number, number]; tolerance: number; softness: number; edgeConnected: boolean };
export interface CropRect { x: number; y: number; w: number; h: number }
export interface CropState { rect: CropRect; quarterTurns: 0 | 1 | 2 | 3; flipH: boolean; flipV: boolean }
export interface EditOpened {
  session: number; width: number; height: number; proxyW: number; proxyH: number;
  srcFormat: SrcFormat; hasAlpha: boolean; fileSize: number;
  /** 能否覆盖原图（SVG / PSD / 多页 TIFF 为假）。 */
  overwriteAllowed: boolean;
}
export interface PreviewResult { rev: number; bytes: number; approx: boolean; format: OutFormat; width: number; height: number }
export type SaveMode = { kind: "copy" } | { kind: "overwrite" } | { kind: "saveAs"; path: string };
export interface SaveReport { id: FileId; name: string; bytes: number; token: number | null; outside: boolean }
export interface CompressMemory { quality: number; maxEdgeOn: boolean; maxEdge: number; pngMode: PngMode }
export interface ConvertMemory { format: OutFormat; quality: number; fill: [number, number, number]; svgSize: SvgSize }
export type CropRatio = "free" | "1:1" | "4:3" | "16:9" | "custom";
export interface CropMemory { ratio: CropRatio; customW: number; customH: number; portrait: boolean }
export interface RemoveBgMemory {
  mode: "alpha" | "color"; threshold: number; below: boolean; tolerance: number; softness: number; edgeConnected: boolean;
}
export interface EditParamsMemory {
  tab: EditTab; compress: CompressMemory; crop: CropMemory; removeBg: RemoveBgMemory; convert: ConvertMemory;
}

export type BatchOp = "compress" | "convert";
export type SkipReason = "unsupported" | "animated" | "inOutput" | "notFound" | "noCodec" | "noPreview";

export interface SkipItem {
  id: FileId;
  name: string;
  reason: SkipReason;
}

export interface BatchPlan {
  process: FileId[];
  skipped: SkipItem[];
}

export type FailReason = "notFound" | "decode" | "tooLarge" | "encode" | "readOnly" | "diskFull" | "denied" | "noCodec" | "other";

export interface Failure {
  id: FileId;
  name: string;
  reason: FailReason;
}

export interface BatchSummary {
  /** 成功产出的张数 */
  processed: number;
  failed: Failure[];
  skipped: SkipItem[];
  /** 成功各张的原大小减产出大小之和，可为负 */
  savedBytes: number;
  /** 撤销用；没有产出时为 null */
  token: number | null;
  cancelled: boolean;
}

/** 批量任务经 Channel 推来的事件：节流的进度（done = 成功 + 失败），最后一次进度之后是 finished。 */
export type BatchEvent =
  | { kind: "progress"; done: number; total: number; failed: number; savedBytes: number }
  | ({ kind: "finished" } & BatchSummary);

export type BatchError = "busy" | "invalid" | "noRoot";

/** 默认看图工具的状态；supported 为假时界面上不显示任何相关入口。 */
export interface DefaultAppStatus { supported: boolean; isDefault: boolean }
export type DefaultAppOutcome = "done" | "settings" | "failed";

// ---- 素材库与标注（V1.2-A）：与 src-tauri/src/library/ 的序列化逐字对应 ----
export type LibraryId = number;
export type LibStateWire = "loading" | "ready" | "offline" | "readOnly";
/** path 仅用于显示 */
export interface LibraryInfo { id: LibraryId; name: string; path: string; count: number | null; state: LibStateWire; isDefault: boolean }
export interface LibrarySource { page: string; title: string; image: string; collectedMs: number }
export interface AnnotFull { library: LibraryId; tags: string[]; rating: number | null; note: string | null; source: LibrarySource | null }
export interface TagInfo { name: string; count: number; depth: number }
/** rel 相对会话根，"" 表示整个根都在这个库里 */
export interface RootLib { id: LibraryId; rel: string }
export interface AnnotBrief { id: FileId; tags: string[]; rating?: number; hasNote?: boolean; hasSource?: boolean }
export type NoticeCode = "restored" | "merged" | "readOnly" | "writeFailed" | "inboxFailed";
export type LibraryEvent =
  | { type: "libraries"; items: LibraryInfo[] }
  | { type: "rootLibs"; generation: number; items: RootLib[] }
  | { type: "annots"; generation: number; items: AnnotBrief[] }
  | { type: "annotsCleared"; generation: number; ids: FileId[] }
  | { type: "tags" }
  | { type: "notice"; code: NoticeCode; library: LibraryId }
  | { type: "inbox"; count: number };

// ---- 浏览器扩展（V1.2-B）：与 src-tauri/src/collect/register.rs 的序列化逐字对应 ----
export type CollectorRepairReason = "missing" | "wrongPath" | "transient";
export type CollectorStatus =
  | { state: "connected"; lastSeenMs: number; ext: string }
  | { state: "notInstalled" }
  | { state: "needsRepair"; reason: CollectorRepairReason }
  | { state: "outdated" }
  | { state: "noBrowser" };
export interface CollectorInfo { status: CollectorStatus; storeReady: { chrome: boolean; edge: boolean } }
export type CollectorBrowser = "chrome" | "edge";
export interface EditResult { snapshot: number | null; done: number; notInLibrary: number; readOnly: number }
export interface TagOpResult { snapshot: number | null; done: number; skipped: string[] }
export type WithToken<T> = T & { token: number | null };
export type AddTarget = { kind: "root" } | { kind: "dir"; rel: string } | { kind: "path"; path: string };
export type LibError =
  | { code: "nested"; name: string }
  | { code: "forbidden" | "notFound" | "notWritable" | "alreadyAdded" | "unavailable" | "invalidName" };
