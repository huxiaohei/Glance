import { pruneRecent, pushRecent, type Target } from "../shared/targets";
import type { Hello } from "../shared/proto";

export interface State {
  hello: Hello | null;
  recent: Target[];
  tags: string[];
}

const valid = (t: any): t is Target =>
  t && typeof t === "object" && (t.lib === null || typeof t.lib === "string") && typeof t.rel === "string";

export async function getState(): Promise<State> {
  const s = await chrome.storage.local.get(["hello", "recent", "tags"]);
  return {
    hello: s.hello ?? null,
    recent: Array.isArray(s.recent) ? s.recent.filter(valid) : [],
    tags: Array.isArray(s.tags) ? s.tags.filter((x: unknown) => typeof x === "string") : [],
  };
}

export async function setHello(hello: Hello | null): Promise<void> {
  if (hello) {
    const recent = pruneRecent((await getState()).recent, hello.libs);
    await chrome.storage.local.set({ hello, recent });
  } else {
    await chrome.storage.local.remove("hello");
  }
}

export async function setTags(tags: string[]): Promise<void> {
  await chrome.storage.local.set({ tags });
}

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
