import { CodedError } from "../shared/errors";
import type { FetchMsg, FetchReply } from "../shared/messages";

export const MAX_BYTES = 100 * 1024 * 1024;

function fromBase64(b: string): Uint8Array {
  const bin = atob(b);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

function checked(bytes: Uint8Array): Uint8Array {
  if (bytes.length > MAX_BYTES) throw new CodedError("tooLarge");
  return bytes;
}

function decodeDataUrl(src: string): Uint8Array {
  const comma = src.indexOf(",");
  if (comma < 0) throw new CodedError("fetchFailed");
  const head = src.slice(5, comma);
  const body = src.slice(comma + 1);
  try {
    if (/;base64$/i.test(head)) return checked(fromBase64(decodeURIComponent(body)));
    return checked(new TextEncoder().encode(decodeURIComponent(body)));
  } catch (e) {
    if (e instanceof CodedError) throw e;
    throw new CodedError("fetchFailed");
  }
}

async function viaPage(src: string, tabId: number, frameId: number): Promise<Uint8Array> {
  let r: FetchReply | undefined;
  try {
    const msg: FetchMsg = { type: "glance:fetch", url: src };
    r = await chrome.tabs.sendMessage(tabId, msg, { frameId });
  } catch {
    r = undefined;
  }
  if (!r || !r.ok || typeof r.data !== "string") throw new CodedError("fetchFailed");
  // base64 解码前先按长度估算，免得为超限的数据白分配内存
  if ((r.data.length / 4) * 3 > MAX_BYTES + 3) throw new CodedError("tooLarge");
  try {
    return checked(fromBase64(r.data));
  } catch (e) {
    if (e instanceof CodedError) throw e;
    throw new CodedError("fetchFailed");
  }
}

/**
 * 取图：`data:` 直接解码；`blob:` 交页面脚本；其余先用后台带 cookie 的 `fetch`，
 * 失败（含非 2xx）再请页面脚本取。都失败抛 `fetchFailed`，超过 100 MiB 抛 `tooLarge`。
 */
export async function fetchImage(src: string, tabId: number, frameId: number): Promise<Uint8Array> {
  if (src.startsWith("data:")) return decodeDataUrl(src);
  if (src.startsWith("blob:")) return viaPage(src, tabId, frameId);
  try {
    const res = await fetch(src, { credentials: "include" });
    if (res.ok) {
      const len = Number(res.headers.get("content-length"));
      if (Number.isFinite(len) && len > MAX_BYTES) throw new CodedError("tooLarge");
      return checked(new Uint8Array(await res.arrayBuffer()));
    }
  } catch (e) {
    if (e instanceof CodedError) throw e;
  }
  return viaPage(src, tabId, frameId);
}
