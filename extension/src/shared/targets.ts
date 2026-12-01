import type { Hello, LibBrief } from "./proto";

export type Target = { lib: string | null; rel: string };

const same = (a: Target, b: Target) => a.lib === b.lib && a.rel === b.rel;

/** 最近目标：去重、最新在前、最多 `max` 个；收集箱（lib 为空）不进最近。 */
export function pushRecent(list: Target[], t: Target, max = 3): Target[] {
  if (t.lib === null) return list;
  return [t, ...list.filter((x) => !same(x, t))].slice(0, max);
}

/** 去掉库已不在 `hello` 结果里的目标。 */
export function pruneRecent(list: Target[], libs: LibBrief[]): Target[] {
  const uids = new Set(libs.map((l) => l.uid));
  return list.filter((t) => t.lib !== null && uids.has(t.lib));
}

/** 显示用名字：收集箱是 hello 给的名字；库内是“库名 / 相对目录”。 */
export function targetLabel(t: Target, hello: Hello, _msg: (k: string) => string): string {
  if (t.lib === null) return hello.inbox;
  const lib = hello.libs.find((l) => l.uid === t.lib);
  if (!lib) return "";
  return t.rel ? `${lib.name} / ${t.rel}` : lib.name;
}

/** 弹层的目标列表：收集箱在前，加最近目标；按 lib+rel 去重，去掉库已不在 `hello` 里的。 */
export function dialogTargets(recent: Target[], hello: Hello): Target[] {
  const out: Target[] = [{ lib: null, rel: "" }];
  const uids = new Set(hello.libs.map((l) => l.uid));
  for (const t of recent) {
    if (t.lib === null || !uids.has(t.lib) || out.some((x) => same(x, t))) continue;
    out.push(t);
  }
  return out.slice(0, 4);
}
