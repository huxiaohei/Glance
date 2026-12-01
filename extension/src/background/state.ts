import { pruneRecent, pushRecent, type Target } from "../shared/targets";
import type { Hello } from "../shared/proto";

export interface State {
  hello: Hello | null;
  /** 最近一次 hello 失败的错误码（`version` 表示扩展过旧）。 */
  helloErr: string | null;
  recent: Target[];
  tags: string[];
}

const valid = (t: any): t is Target =>
  t && typeof t === "object" && (t.lib === null || typeof t.lib === "string") && typeof t.rel === "string";

export async function getState(): Promise<State> {
  const s = await chrome.storage.local.get(["hello", "helloErr", "recent", "tags"]);
  return {
    hello: s.hello ?? null,
    helloErr: typeof s.helloErr === "string" ? s.helloErr : null,
    recent: Array.isArray(s.recent) ? s.recent.filter(valid) : [],
    tags: Array.isArray(s.tags) ? s.tags.filter((x: unknown) => typeof x === "string") : [],
  };
}

export async function setHello(hello: Hello | null, err?: string): Promise<void> {
  if (hello) {
    const recent = pruneRecent((await getState()).recent, hello.libs);
    await chrome.storage.local.set({ hello, recent });
    await chrome.storage.local.remove("helloErr");
  } else {
    await chrome.storage.local.remove("hello");
    if (err) await chrome.storage.local.set({ helloErr: err });
    else await chrome.storage.local.remove("helloErr");
  }
}

export { setTags } from "../shared/storage";

export async function noteRecent(t: Target): Promise<void> {
  const { recent } = await getState();
  await chrome.storage.local.set({ recent: pushRecent(recent, t) });
}

export async function removeRecent(t: Target): Promise<void> {
  const { recent } = await getState();
  await chrome.storage.local.set({
    recent: recent.filter((x) => !(x.lib === t.lib && x.rel === t.rel)),
  });
}
