import type { HostClient } from "../shared/client";
import { CodedError, errorMessageKey } from "../shared/errors";
import { safeThumb, type CollectMsg, type CollectReply, type ToastMsg } from "../shared/messages";
import type { CollectResult, Failure } from "../shared/proto";
import { sanitizeTags } from "../shared/tags";
import type { Target } from "../shared/targets";
import { fetchImage } from "./fetchImage";
import { getState, noteRecent, removeRecent } from "./state";
import { sendToTab } from "../shared/tabSend";

export interface Item {
  src: string;
  pageUrl: string;
  title: string;
  target: Target;
  group: string;
  shot?: string;
  /** 这一批用的标签；缺省用扩展里存的。 */
  tags?: string[];
  bytes?: Uint8Array;
}

export interface TabRef {
  id: number;
  frameId?: number;
}

/** 外部依赖，测试里换成假的。 */
export interface Deps {
  client(): Promise<HostClient>;
  rebuildMenu(): Promise<void>;
  msg(key: string, subs?: string | string[]): string;
}

async function toast(tabId: number, kind: ToastMsg["kind"], text: string, extra: Pick<ToastMsg, "reveal" | "thumb"> = {}) {
  const m: ToastMsg = { type: "glance:toast", kind, text, ...extra };
  try {
    await sendToTab(tabId, m);
  } catch {
    /* 页面没有脚本（如已关闭）：忽略 */
  }
}

/** 取图 → 交给本机收件 → 更新最近 → 页面提示。 */
export async function collectOne(
  item: Item,
  tab: TabRef,
  deps: Deps,
  opts: { silent?: boolean } = {},
): Promise<CollectResult & { ok: true } | Failure> {
  const say = (kind: ToastMsg["kind"], text: string, extra: Pick<ToastMsg, "reveal" | "thumb"> = {}) =>
    opts.silent ? Promise.resolve() : toast(tab.id, kind, text, extra);
  const failWith = async (code: string): Promise<Failure> => {
    await say("error", deps.msg(errorMessageKey(code)));
    return { ok: false, code };
  };

  let bytes = item.bytes;
  if (!bytes) {
    try {
      bytes = await fetchImage(item.src, tab.id, tab.frameId ?? 0);
    } catch (e) {
      return failWith(e instanceof CodedError ? e.code : "fetchFailed");
    }
  }

  const isWeb = /^https?:/i.test(item.src);
  const tags = sanitizeTags(item.tags ?? (await getState()).tags);
  const client = await deps.client();
  const r = await client.collect(
    {
      lib: item.target.lib,
      rel: item.target.rel,
      imageUrl: isWeb ? item.src : "",
      pageUrl: item.pageUrl,
      title: item.title,
      tags,
      group: item.group,
      ...(item.shot ? { shot: item.shot } : {}),
    },
    bytes,
  );
  if (!r.ok) {
    if (r.code === "badTarget") {
      await removeRecent(item.target);
      await deps.rebuildMenu();
    }
    return failWith(r.code);
  }
  await noteRecent(item.target);
  await deps.rebuildMenu();
  const thumb = safeThumb(item.src);
  await say(r.status === "saved" ? "saved" : "exists", deps.msg(r.status === "saved" ? "toast_saved" : "toast_exists", [r.place, r.name]), {
    ...(r.reveal ? { reveal: r.reveal } : {}),
    ...(thumb ? { thumb } : {}),
  });
  return r;
}

/** 一批图顺序收：多于一张时每张前发“正在收进 i / N”，最后发汇总；同一批共用 `group`。提示都发给顶层框架。 */
export async function collectBatch(m: CollectMsg, tab: TabRef, deps: Deps): Promise<CollectReply> {
  const out: CollectReply = { saved: 0, exists: 0, failed: 0 };
  const many = m.items.length > 1;
  const top = { id: tab.id, frameId: 0 };
  for (const [i, it] of m.items.entries()) {
    if (many) await toastTop(top, "progress", deps.msg("progress_collecting", [String(i + 1), String(m.items.length)]));
    const r = await collectOne(
      {
        src: it.src,
        pageUrl: m.pageUrl,
        title: m.title,
        target: m.target,
        group: m.group,
        ...(m.tags ? { tags: sanitizeTags(m.tags) } : {}),
        ...(it.shot ? { shot: it.shot } : {}),
      },
      tab,
      deps,
      { silent: many },
    );
    if (!r.ok) out.failed++;
    else if (r.status === "saved") out.saved++;
    else out.exists++;
  }
  if (many) {
    let text = deps.msg("summary_done", String(out.saved));
    if (out.exists > 0) text += deps.msg("summary_exists", String(out.exists));
    if (out.failed > 0) text += deps.msg("summary_failed", String(out.failed));
    await toastTop(top, out.failed > 0 && out.saved === 0 ? "error" : "saved", text);
  }
  return out;
}

export async function toastTop(tab: TabRef, kind: ToastMsg["kind"], text: string) {
  const m: ToastMsg = { type: "glance:toast", kind, text };
  try {
    await sendToTab(tab.id, m, 0);
  } catch {
    /* 页面没有脚本：忽略 */
  }
}
