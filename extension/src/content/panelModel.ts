import type { Hello, TreeDir, TreeList } from "../shared/proto";
import type { Target } from "../shared/targets";

export interface Row {
  rel: string;
  name: string;
  depth: number;
  hasKids: boolean;
  open: boolean;
}

/** 先序列表 + 展开集合 → 可见行；第一层（depth 0）默认展开，更深的按集合展开。 */
export function visibleRows(dirs: TreeDir[], expanded: Set<string>): Row[] {
  const out: Row[] = [];
  // 当前可见祖先链上第一个收起的深度；比它深的行都隐藏。
  let hideBelow = Infinity;
  for (let i = 0; i < dirs.length; i++) {
    const dir = dirs[i];
    if (dir.depth > hideBelow) continue;
    hideBelow = Infinity;
    const hasKids = i + 1 < dirs.length && dirs[i + 1].depth > dir.depth;
    const open = dir.depth === 0 || expanded.has(dir.rel);
    out.push({ rel: dir.rel, name: dir.name, depth: dir.depth, hasKids, open });
    if (!open) hideBelow = dir.depth;
  }
  return out;
}

/** 面板默认停的库：最近目标里第一个在线的库 → hello.default → 第一个在线库 → null。 */
export function defaultLib(hello: Hello, recent: Target[]): string | null {
  const online = new Set(hello.libs.filter((l) => !l.offline).map((l) => l.uid));
  const def = hello.default != null && online.has(hello.default) ? hello.default : null;
  // lib 为 null 的最近目标是默认库的收集箱，按默认库算。
  for (const t of recent) {
    const lib = t.lib === null ? def : t.lib;
    if (lib !== null && online.has(lib)) return lib;
  }
  if (def !== null) return def;
  return hello.libs.find((l) => !l.offline)?.uid ?? null;
}

/** 每个库一份，ttl 内复用；null 与抛错都不缓存；并发请求共用同一个 Promise。 */
export class TreeCache {
  private done = new Map<string, { at: number; value: TreeList }>();
  private pending = new Map<string, Promise<TreeList | null>>();

  constructor(
    private fetch: (lib: string) => Promise<TreeList | null>,
    private now: () => number = Date.now,
    private ttlMs = 10_000,
  ) {}

  get(lib: string): Promise<TreeList | null> {
    const hit = this.done.get(lib);
    if (hit && this.now() - hit.at < this.ttlMs) return Promise.resolve(hit.value);
    const running = this.pending.get(lib);
    if (running) return running;
    let p: Promise<TreeList | null>;
    try {
      p = this.fetch(lib);
    } catch {
      return Promise.resolve(null); // 同步抛错：不进 pending
    }
    const tracked = p.then(
      (value) => {
        if (value) this.done.set(lib, { at: this.now(), value });
        return value;
      },
      () => null,
    ).finally(() => {
      if (this.pending.get(lib) === tracked) this.pending.delete(lib);
    });
    this.pending.set(lib, tracked);
    return tracked;
  }
}

/** 自动滚动：指针距列表上下边缘 band 内返回 -1 / +1，否则 0。 */
export function edgeDir(clientY: number, rect: { top: number; bottom: number }, band = 32): -1 | 0 | 1 {
  if (clientY < rect.top + band) return -1;
  if (clientY > rect.bottom - band) return 1;
  return 0;
}

// 要与 src-tauri/src/collect/target.rs 的 seg_ok / rel_ok 保持同步（含 IGNORED_DIRS、.glance 变体、点开头与控制字符）。
// 这些规则只管“要新建”的名字；磁盘上已有的文件夹不过这一关。
const IGNORED = new Set([".git", "node_modules", ".svn", "__pycache__", "$RECYCLE.BIN", "System Volume Information"]);

/** 单个新文件夹名是否合法，结论与收件进程一致。 */
export function validFolderName(name: string): boolean {
  if (name === "" || name === "." || name === "..") return false;
  if (/[/\\:*?"<>|]/.test(name)) return false;
  // 点开头的文件夹 Glance 扫描时跳过；控制字符在 Windows 上建不出来。
  if (name.startsWith(".") || /[\u0000-\u001f\u007f]/.test(name)) return false;
  if (/[. ]$/.test(name)) return false;
  const stem = name.split(".")[0].toUpperCase();
  if (["CON", "PRN", "AUX", "NUL"].includes(stem) || /^(COM|LPT)[1-9]$/.test(stem)) return false;
  if (IGNORED.has(name)) return false;
  return name.toLowerCase() !== ".glance";
}
