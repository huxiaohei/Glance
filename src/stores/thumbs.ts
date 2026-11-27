import { create } from "zustand";
import type { FileId, ThumbEvent, Tier, Unavailable } from "../ipc/types";

export interface ReadyThumb { tier: Tier; v: string }

export interface ThumbsState {
  ready: Map<FileId, ReadyThumb>;   // 已就绪的最高档位，及其生成时的文件版本
  broken: Set<FileId>;
  /** 不能显示的，带原因（缺系统解码组件 / 没有预览图）；与 broken 互斥。 */
  unavailable: ReadonlyMap<FileId, Unavailable>;
  apply(e: ThumbEvent): void;
  applyMany(events: ThumbEvent[]): void;   // 一次更新应用多条事件
  markReady(items: { id: FileId; v: string }[], tier: Tier): void;
  /** 清除这些文件的损坏与缺组件标记；就绪状态保留，旧图继续显示到新版本就绪。 */
  forget(ids: FileId[]): void;
  /** 清除全部损坏与缺组件标记（刷新时重试）；就绪状态保留。 */
  clearBroken(): void;
  reset(): void;
}

export const useThumbs = create<ThumbsState>((set) => ({
  ready: new Map(),
  broken: new Set(),
  unavailable: new Map(),

  apply: (e) => useThumbs.getState().applyMany([e]),

  // 事件按顺序生效：ready 说明文件读得出，清除损坏与不能显示标记；同一批里后到的为准
  applyMany: (events) =>
    set((s) => {
      let ready: Map<FileId, ReadyThumb> | null = null;
      const marks = new Marks(s);
      for (const e of events) {
        if (e.type === "broken") {
          marks.unmark("unavailable", e.id);
          marks.mark("broken", e.id);
          continue;
        }
        if (e.type === "unavailable") {
          marks.unmark("broken", e.id);
          marks.setReason(e.id, e.reason);
          continue;
        }
        marks.unmark("broken", e.id);
        marks.unmark("unavailable", e.id);
        if (supersedes((ready ?? s.ready).get(e.id), e.tier, e.v)) {
          ready ??= new Map(s.ready);
          ready.set(e.id, { tier: e.tier, v: e.v });
        }
      }
      return { ...(ready && { ready }), ...marks.changed() };
    }),

  markReady: (items, tier) =>
    set((s) => {
      let next: Map<FileId, ReadyThumb> | null = null;
      const marks = new Marks(s);
      for (const { id, v } of items) {
        marks.unmark("broken", id);
        marks.unmark("unavailable", id);
        if (!supersedes((next ?? s.ready).get(id), tier, v)) continue;
        next ??= new Map(s.ready);
        next.set(id, { tier, v });
      }
      return { ...(next && { ready: next }), ...marks.changed() };
    }),

  forget: (ids) =>
    set((s) => {
      const marks = new Marks(s);
      for (const id of ids) {
        marks.unmark("broken", id);
        marks.unmark("unavailable", id);
      }
      return marks.changed();
    }),

  clearBroken: () =>
    set((s) => ({
      ...(s.broken.size > 0 && { broken: new Set<FileId>() }),
      ...(s.unavailable.size > 0 && { unavailable: new Map<FileId, Unavailable>() }),
    })),

  reset: () => set({ ready: new Map(), broken: new Set(), unavailable: new Map() }),
}));

/** 这些图都不能显示（缺系统解码组件或没有预览图；空列表为假）：编辑与批量入口据此置灰。 */
export function allUnavailable(unavailable: ReadonlyMap<FileId, Unavailable>, ids: Iterable<FileId>): boolean {
  let any = false;
  for (const id of ids) {
    if (!unavailable.has(id)) return false;
    any = true;
  }
  return any;
}

/** 损坏集合与不能显示映射的写时复制：没变的保持原对象，订阅者不会被无谓地唤醒。 */
class Marks {
  private nextBroken: Set<FileId> | null = null;
  private nextUnavailable: Map<FileId, Unavailable> | null = null;
  constructor(private readonly base: { broken: Set<FileId>; unavailable: ReadonlyMap<FileId, Unavailable> }) {}

  mark(_k: "broken", id: FileId): void {
    const cur = this.nextBroken ?? this.base.broken;
    if (!cur.has(id)) (this.nextBroken ??= new Set(this.base.broken)).add(id);
  }

  setReason(id: FileId, reason: Unavailable): void {
    const cur = this.nextUnavailable ?? this.base.unavailable;
    if (cur.get(id) !== reason) (this.nextUnavailable ??= new Map(this.base.unavailable)).set(id, reason);
  }

  unmark(k: "broken" | "unavailable", id: FileId): void {
    if (k === "broken") {
      const cur = this.nextBroken ?? this.base.broken;
      if (cur.has(id)) (this.nextBroken ??= new Set(this.base.broken)).delete(id);
    } else {
      const cur = this.nextUnavailable ?? this.base.unavailable;
      if (cur.has(id)) (this.nextUnavailable ??= new Map(this.base.unavailable)).delete(id);
    }
  }

  changed(): { broken?: Set<FileId>; unavailable?: Map<FileId, Unavailable> } {
    return {
      ...(this.nextBroken && { broken: this.nextBroken }),
      ...(this.nextUnavailable && { unavailable: this.nextUnavailable }),
    };
  }
}

/**
 * 版本不同，或同版本下档位更高，新状态才替换旧状态。版本不同时不比较修改时间的先后：
 * 替换文件（Finder 替换、cp -p、解压）会保留源文件更早的修改时间。后端生成时读完再核对
 * 一次文件状态，迟到的结果描述的也是它读到的那份字节。
 */
function supersedes(old: ReadyThumb | undefined, tier: Tier, v: string): boolean {
  return !old || old.v !== v || old.tier < tier;
}
