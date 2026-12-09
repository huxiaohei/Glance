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
export interface WireEntry {
  id: FileId; relPath: string; size: number; mtimeMs: number;
  /** 搜索会话里的相关度（越大越相关）；目录会话没有。 */
  score?: number;
  /** 查重结果里的组号（从 1 起）；别处没有。 */
  dup?: number;
}

export type CatalogEvent =
  | { type: "batch"; generation: number; entries: WireEntry[] }
  | { type: "done"; generation: number; total: number }
  | { type: "dims"; generation: number; items: { id: FileId; w?: number; h?: number; shot?: number }[] }
  | { type: "metaProgress"; generation: number; done: number; total: number; finished: boolean }
  | { type: "removed"; generation: number; ids: FileId[] }
  | { type: "renamed"; generation: number; items: { id: FileId; relPath: string }[] }
  | { type: "dirs"; generation: number; dirs: string[] }
  | { type: "dirsChanged"; generation: number; added: string[]; removed: string[] }
  | { type: "watchFailed"; generation: number }
  | { type: "rootGone"; generation: number };

export type RootKind = "folder" | "search";
/** kind 为 search 时 path 是空串（虚拟根，name 只用于显示）。 */
export interface RootInfo { generation: number; kind: RootKind; path: string; name: string; recursive: boolean; focus: FileId | null }

/** 打开失败的错误码。搜索会话与查重的打开还可能以 `{ code: "superseded" }` 拒绝（已有更新的打开请求），不属于这里，按被取代处理。 */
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
  ai?: AiInfo;
}

export type FsErrorCode = "notFound" | "exists" | "invalidName" | "readOnly" | "diskFull" | "denied"
  | "restoreDenied" | "notInTrash" | "tooLarge" | "notAllowed" | "notEmpty" | "other";
export type OpKind = "trash" | "rename" | "move" | "copy" | "edit" | "batch" | "paste" | "annotate" | "collect"
  | "mkdir" | "renameDir" | "trashDir";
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
  | { kind: "newChild"; name: string; parent?: string }
  | { kind: "dir"; dir: string };
/** 新建、重命名、删除文件夹的结果：dir 是相对根目录的写法（删除时是原位置，重命名时是新位置） */
export interface DirOpOk { token: number | null; dir: string }
export type Conflict = "skip" | "keepBoth";
/** 撤销失败的一步：name 只是文件名（最后一级），不是路径 */
export interface UndoFailure { name: string; code: FsErrorCode }
export interface UndoReport { kind: OpKind | null; done: number; failed: UndoFailure[]; superseded: boolean }

export type Theme = "dark" | "light" | "system";
export type Language = "system" | "zh-CN" | "en";
export type WheelAction = "zoom" | "switch";
export type CompareBackground = "dark" | "light" | "checker";
export type StartTab = "recents" | "libraries";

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
  /** 没装浏览器扩展时在收集箱里提示安装 */
  extensionTip: boolean;
  /** 首页上次停在的页签 */
  startTab: StartTab;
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

/** 批量预估的一张：输出大小，读不出或编码失败为 null。 */
export interface EstimateEvent {
  id: FileId;
  bytes: number | null;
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
/** 首页收集箱行（只有默认库带）：path 仅用于显示，打开走 library_open_inbox；count 在没打开过收集箱时为 null */
export interface InboxInfo { path: string; count: number | null; thumbs: string[] }
export interface LibraryInfo { id: LibraryId; name: string; path: string; count: number | null; state: LibStateWire; isDefault: boolean; thumbs: string[]; inbox?: InboxInfo | null }
export interface LibrarySource { page: string; title: string; image: string; collectedMs: number }
export interface AnnotFull { library: LibraryId; tags: string[]; rating: number | null; note: string | null; source: LibrarySource | null }
export interface TagInfo { name: string; count: number; depth: number }
/** rel 相对会话根，"" 表示整个根都在这个库里 */
export interface RootLib { id: LibraryId; rel: string }
export interface AnnotBrief { id: FileId; tags: string[]; rating?: number; hasNote?: boolean; hasSource?: boolean }
export type NoticeCode = "restored" | "merged" | "readOnly" | "writeFailed" | "inboxFailed";
export type LibraryEvent =
  | { type: "libraries"; items: LibraryInfo[] }
  | { type: "rootLibs"; generation: number; items: RootLib[]; inbox: boolean; inboxRel?: string }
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
export type AddTarget = { kind: "root" } | { kind: "dir"; rel: string } | { kind: "path"; path: string } | { kind: "new"; parent: string; name: string };
export type LibError =
  | { code: "nested"; name: string }
  | { code: "forbidden" | "notFound" | "notWritable" | "alreadyAdded" | "unavailable" | "invalidName" | "exists" };

// ---- 搜索与筛选（V1.2-C）：与 src-tauri/src/search/ 的序列化逐字对应 ----

/** AI 生图信息（SD WebUI 或 ComfyUI 写在图里的提示词）；negative 读不出为 null。 */
export interface AiInfo { tool: "webui" | "comfyui"; prompt: string; negative: string | null }

export type SearchScope = { kind: "folder" } | { kind: "all" } | { kind: "lib"; id: LibraryId; dir?: string };
export type TagsCond = { names: string[]; mode: "all" | "any" } | { none: true };
/** 16 格颜色预设（后端 serde 名，顺序见 lib/oklab.ts 的 PRESETS）。 */
export type PresetKey =
  | "red" | "orange" | "yellow" | "green" | "cyan" | "blue" | "purple" | "rose"
  | "brown" | "beige" | "white" | "gray" | "black" | "lowSat" | "vivid" | "alpha";
export type ColorTarget = { hex: string } | { preset: PresetKey };
/** closeness、minShare 都是 0..1。 */
export interface ColorCond { target: ColorTarget; closeness: number; minShare: number }
export type FormatKey =
  | "jpeg" | "png" | "webp" | "gif" | "bmp" | "heic" | "heif" | "avif" | "svg" | "tga" | "tiff" | "psd";
/** [下限, 上限]，null 表示不限。 */
export type Range<T> = [T | null, T | null];
export interface SizeCond { short?: Range<number>; long?: Range<number> }
export type OrientCond = { shape: "landscape" | "portrait" | "square" } | { ratio: string };
export type RatingCond = { min: number } | { none: true };
export type TimeField = "collected" | "shot" | "mtime";
export type TimePreset = "today" | "7d" | "30d";
/** from、to 是 `YYYY-MM-DD`（含两端），null 表示不限。 */
export type TimeCond =
  | { field: TimeField; preset: TimePreset }
  | { field: TimeField; from: string | null; to: string | null };
export interface MoreCond {
  alpha?: boolean; animated?: boolean; gps?: boolean; ai?: boolean; source?: boolean;
  domains?: string[]; bytes?: Range<number>; cameras?: string[];
}
/** label 只用于显示：文件名；剪贴板图为空串（由前端给文案）。 */
export type SimilarCond = { id: FileId; label: string } | { probe: number; label: string };
export interface SearchQuery {
  text: string;
  scope: SearchScope;
  tags?: TagsCond;
  colors?: ColorCond[];
  formats?: FormatKey[];
  size?: SizeCond;
  orient?: OrientCond;
  rating?: RatingCond;
  time?: TimeCond;
  more?: MoreCond;
  similar?: SimilarCond;
}
/** 前端的时钟：tzOffsetMin 是当地比 UTC 快的分钟数。 */
export interface Clock { nowMs: number; tzOffsetMin: number }

/** items 已按相关度排好。 */
export interface SearchQueryResult { items: { id: FileId; score: number }[]; pending: number; offline: number }
/** 范围里还没建好、判断不了的张数与离线的素材库数。 */
export interface SearchCounts { pending: number; offline: number }
export interface SearchOpened { root: RootInfo; pending: number; offline: number }
export type DupMode = "exact" | "near";

export type ProbeKind = "file" | "clipboard";
/** 剪贴板图的 label 为空串，显示名由前端按界面语言给。 */
export interface ProbeOk { probe: number; label: string; kind: ProbeKind }
export type ProbeError = "notImage" | "unreadable" | "empty";

export interface FeatureInfo { colors: { hex: string; share: number }[]; alphaShare: number }
export interface Facets {
  formats: { key: FormatKey | string; count: number }[];
  cameras: { name: string; count: number }[];
  domains: { name: string; count: number }[];
}

export interface IndexStatus { indexed: number; total: number; bytes: number; unwatched: number }
/** 后端按库的 uid 存盘、发来时已换成当次的 LibraryId；missing：范围里的库已不在清单里（编号为 0，结果为空）。 */
export interface SmartFolder { id: number; name: string; query: SearchQuery; missing?: boolean }
export interface SmartCount { id: number; count: number }

/** `search` 事件（全局，不带 generation，sessionCounts 除外）。 */
export type SearchEvent =
  | { type: "progress"; done: number; total: number }
  | { type: "changed"; roots: number[] }
  | { type: "sessionCounts"; generation: number; pending: number; offline: number }
  | { type: "smartCounts"; items: SmartCount[] }
  | { type: "smartFolders"; items: SmartFolder[] }
  | { type: "dupProgress"; done: number; total: number }
  | ({ type: "indexState" } & IndexStatus);
