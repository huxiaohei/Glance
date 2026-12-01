import type { HostClient } from "../shared/client";
import { CodedError, errorMessageKey } from "../shared/errors";
import type { ToastMsg } from "../shared/messages";
import type { CollectResult, Failure } from "../shared/proto";
import type { Target } from "../shared/targets";
import { fetchImage } from "./fetchImage";
import { getState, noteRecent, removeRecent } from "./state";

export interface Item {
  src: string;
  pageUrl: string;
  title: string;
  target: Target;
  group: string;
  shot?: string;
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

async function toast(tabId: number, kind: ToastMsg["kind"], text: string) {
  const m: ToastMsg = { type: "glance:toast", kind, text };
  try {
    await chrome.tabs.sendMessage(tabId, m);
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
  const say = (kind: ToastMsg["kind"], text: string) => (opts.silent ? Promise.resolve() : toast(tab.id, kind, text));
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
  const { tags } = await getState();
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
  await say(r.status === "saved" ? "saved" : "exists", deps.msg(r.status === "saved" ? "toast_saved" : "toast_exists", [r.place, r.name]));
  return r;
}
