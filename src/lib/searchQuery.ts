import { t, type MessageKey } from "../i18n";
import type {
  Clock, MoreCond, Range, RootInfo, RootLib, SearchQuery, SearchScope, SizeCond, TagsCond, TimeCond,
} from "../ipc/types";
import { formatBytes } from "./formatBytes";
import { PRESETS } from "./oklab";

type MoreKey = "alpha" | "animated" | "gps" | "ai" | "source" | "domains" | "bytes" | "cameras";
/** 胶囊的身份：一个条件（或条件的一部分）一枚；颜色按在列表里的序号。 */
export type ChipKey =
  | "tags" | "formats" | "size.short" | "size.long" | "orient" | "rating" | "time" | "similar"
  | MoreKey | `color:${number}`;
/** color 是 CSS background（颜色胶囊的色点）；其余胶囊没有。 */
export interface Chip { key: ChipKey; label: string; color?: string }

export function emptyQuery(scope: SearchScope): SearchQuery {
  return { text: "", scope };
}

export function hasText(q: SearchQuery): boolean {
  return q.text.trim() !== "";
}

const MORE_KEYS: MoreKey[] = ["alpha", "animated", "gps", "ai", "source", "domains", "bytes", "cameras"];

function rangeOn<T>(r: Range<T> | undefined): boolean {
  return !!r && (r[0] !== null || r[1] !== null);
}

/** 名单为空的“标签”不是条件（弹层里取消勾选最后一个标签时会出现）。 */
function tagsOn(c: TagsCond | undefined): boolean {
  return !!c && ("none" in c || c.names.length > 0);
}

/** 两端都不限的日期范围不是条件。 */
function timeOn(c: TimeCond | undefined): boolean {
  return !!c && ("preset" in c || c.from !== null || c.to !== null);
}

function moreKeys(m: MoreCond): MoreKey[] {
  return MORE_KEYS.filter((k) => {
    const v = m[k];
    if (k === "domains" || k === "cameras") return !!v && (v as string[]).length > 0;
    if (k === "bytes") return rangeOn(m.bytes);
    return v === true;
  });
}

/** 生效的条件（不含文字与范围），按胶囊显示顺序；胶囊与 isEmpty 共用。 */
function activeKeys(q: SearchQuery): ChipKey[] {
  const keys: ChipKey[] = [];
  if (q.similar) keys.push("similar");
  if (tagsOn(q.tags)) keys.push("tags");
  q.colors?.forEach((_, i) => keys.push(`color:${i}`));
  if (q.formats && q.formats.length > 0) keys.push("formats");
  if (rangeOn(q.size?.short)) keys.push("size.short");
  if (rangeOn(q.size?.long)) keys.push("size.long");
  if (q.orient) keys.push("orient");
  if (q.rating) keys.push("rating");
  if (timeOn(q.time)) keys.push("time");
  if (q.more) keys.push(...moreKeys(q.more));
  return keys;
}

/** 没有文字也没有任何条件（范围不算）。 */
export function isEmpty(q: SearchQuery): boolean {
  return !hasText(q) && activeKeys(q).length === 0;
}

const sep = () => t("search.chip.sep");

function rangeText(r: Range<number>, fmt: (n: number) => string): string {
  const [a, b] = r;
  if (a !== null && b !== null) return `${fmt(a)}–${fmt(b)}`;
  return a !== null ? `≥ ${fmt(a)}` : `≤ ${fmt(b as number)}`;
}

function timeText(c: TimeCond): string {
  const field = t(`search.timeField.${c.field}` as MessageKey);
  let v: string;
  if ("preset" in c) v = t(`search.timePreset.${c.preset}` as MessageKey);
  else if (c.from && c.to) v = t("search.range.both", { a: c.from, b: c.to });
  else if (c.from) v = t("search.range.from", { v: c.from });
  else v = t("search.range.to", { v: c.to ?? "" });
  return t("search.chip.time", { field, v });
}

function chipOf(q: SearchQuery, key: ChipKey): Chip {
  if (key.startsWith("color:")) {
    const c = q.colors![Number(key.slice(6))];
    const hex = "hex" in c.target;
    const preset = "preset" in c.target ? c.target.preset : null;
    const name = hex ? (c.target as { hex: string }).hex.toUpperCase() : t(`search.preset.${preset}` as MessageKey);
    const color = hex ? (c.target as { hex: string }).hex : PRESETS.find((p) => p.key === preset)?.swatch;
    return { key, label: t("search.chip.color", { name, pct: Math.round(c.minShare * 100) }), color };
  }
  const m = q.more as MoreCond;
  const label = ((): string => {
    switch (key as Exclude<ChipKey, `color:${number}`>) {
      case "tags": {
        const c = q.tags!;
        if ("none" in c) return t("search.chip.noTags");
        const v = c.names.join(sep());
        return t(c.mode === "any" ? "search.chip.tagsAny" : "search.chip.tags", { v });
      }
      case "formats": return t("search.chip.formats", { v: q.formats!.map((f) => f.toUpperCase()).join(sep()) });
      case "size.short": return t("search.chip.short", { v: rangeText((q.size as SizeCond).short!, String) });
      case "size.long": return t("search.chip.long", { v: rangeText((q.size as SizeCond).long!, String) });
      case "orient": {
        const o = q.orient!;
        return t("search.chip.orient", { v: "shape" in o ? t(`search.shape.${o.shape}` as MessageKey) : o.ratio });
      }
      case "rating": {
        const r = q.rating!;
        return "none" in r ? t("search.chip.noRating") : t("search.chip.rating", { n: r.min });
      }
      case "time": return timeText(q.time!);
      case "similar": {
        const s = q.similar!;
        return s.label === "" ? t("search.chip.similarClipboard") : t("search.chip.similar", { name: s.label });
      }
      case "alpha": case "animated": case "gps": case "ai": case "source":
        return t(`search.chip.${key}` as MessageKey);
      case "domains": return t("search.chip.domains", { v: m.domains!.join(sep()) });
      case "cameras": return t("search.chip.cameras", { v: m.cameras!.join(sep()) });
      case "bytes": return t("search.chip.bytes", { v: rangeText(m.bytes!, formatBytes) });
    }
  })();
  return { key, label };
}

/** 生效条件的胶囊（文字走 i18n）；搜索框里的文字与范围不是胶囊。 */
export function chips(q: SearchQuery): Chip[] {
  return activeKeys(q).map((k) => chipOf(q, k));
}

/** 合并条件；值为 undefined 的键即去掉该条件；`more`、`size` 空了整个去掉。不改原对象。 */
export function setCond(q: SearchQuery, patch: Partial<SearchQuery>): SearchQuery {
  const out: Record<string, unknown> = { ...q, ...patch };
  for (const k of Object.keys(out)) if (out[k] === undefined) delete out[k];
  const next = out as unknown as SearchQuery;
  if (next.more) {
    const m = { ...next.more };
    if (m.domains?.length === 0) delete m.domains;
    if (m.cameras?.length === 0) delete m.cameras;
    if (m.bytes && !rangeOn(m.bytes)) delete m.bytes;
    next.more = moreKeys(m).length === 0 ? undefined : m;
    if (!next.more) delete next.more;
  }
  if (next.size) {
    const z = { ...next.size };
    if (!rangeOn(z.short)) delete z.short;
    if (!rangeOn(z.long)) delete z.long;
    next.size = z.short || z.long ? z : undefined;
    if (!next.size) delete next.size;
  }
  if (!tagsOn(next.tags)) delete next.tags;
  if (!timeOn(next.time)) delete next.time;
  if (next.colors && next.colors.length === 0) delete next.colors;
  if (next.formats && next.formats.length === 0) delete next.formats;
  return next;
}

/** 去掉一枚胶囊对应的条件。 */
export function removeChip(q: SearchQuery, key: ChipKey): SearchQuery {
  if (key.startsWith("color:")) {
    const i = Number(key.slice(6));
    return setCond(q, { colors: (q.colors ?? []).filter((_, j) => j !== i) });
  }
  switch (key as Exclude<ChipKey, `color:${number}`>) {
    case "tags": return setCond(q, { tags: undefined });
    case "formats": return setCond(q, { formats: undefined });
    case "size.short": return setCond(q, { size: { ...q.size, short: undefined } });
    case "size.long": return setCond(q, { size: { ...q.size, long: undefined } });
    case "orient": return setCond(q, { orient: undefined });
    case "rating": return setCond(q, { rating: undefined });
    case "time": return setCond(q, { time: undefined });
    case "similar": return setCond(q, { similar: undefined });
    default: return setCond(q, { more: { ...q.more, [key]: undefined } });
  }
}

/** 键顺序无关的深比较（undefined 的键当作没有）。 */
function canon(v: unknown): unknown {
  if (Array.isArray(v)) return v.map(canon);
  if (v && typeof v === "object") {
    const o = v as Record<string, unknown>;
    return Object.fromEntries(
      Object.keys(o).filter((k) => o[k] !== undefined).sort().map((k) => [k, canon(o[k])]),
    );
  }
  return v;
}

export function sameQuery(a: SearchQuery, b: SearchQuery): boolean {
  return JSON.stringify(canon(a)) === JSON.stringify(canon(b));
}

/** 前端的时钟；偏移是当地比 UTC 快的分钟数（与 getTimezoneOffset 反号，UTC 时是 0 而不是 -0）。 */
export function clockNow(): Clock {
  return { nowMs: Date.now(), tzOffsetMin: 0 - new Date().getTimezoneOffset() };
}

/** 默认范围（设计 10.1）：根在素材库里（rel 为空）或当前是搜索会话 → 全部素材库，否则当前文件夹。 */
export function defaultScope(root: RootInfo | null, rootLibs: RootLib[]): SearchScope {
  if (root?.kind === "search") return { kind: "all" };
  return rootLibs.some((l) => l.rel === "") ? { kind: "all" } : { kind: "folder" };
}

/**
 * 选中标签提示后，把搜索框文字里正在输入的 `#片段` 去掉（它已变成标签条件）。
 * 只认末尾那一段、且 `#` 在开头或空白之后；`tag` 是选中的标签，仅为调用处语义清楚，不参与匹配
 * （候选可能靠拼音等方式匹配到，片段不一定是标签的子串）。
 */
export function stripHashTag(text: string, _tag: string): string {
  const m = /(^|\s)#[^\s#]*$/.exec(text);
  return m ? text.slice(0, m.index).replace(/\s+$/, "") : text;
}
