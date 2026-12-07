import { describe, expect, it, vi } from "vitest";
import type { Hello, TreeDir, TreeList } from "../shared/proto";
import { TreeCache, defaultLib, edgeDir, validFolderName, visibleRows } from "./panelModel";

const d = (rel: string): TreeDir => {
  const parts = rel.split("/");
  return { rel, name: parts[parts.length - 1], depth: parts.length - 1 };
};

describe("visibleRows", () => {
  const dirs = [d("a"), d("a/x"), d("a/x/deep"), d("b")];
  it("空展开集合只展开第一层", () => {
    const rows = visibleRows(dirs, new Set());
    expect(rows.map((r) => r.rel)).toEqual(["a", "a/x", "b"]);
    expect(rows.find((r) => r.rel === "a/x")!.hasKids).toBe(true);
    expect(rows.find((r) => r.rel === "b")!.hasKids).toBe(false);
  });
  it("展开 a/x 后出现 a/x/deep", () => {
    const rows = visibleRows(dirs, new Set(["a/x"]));
    expect(rows.map((r) => r.rel)).toEqual(["a", "a/x", "a/x/deep", "b"]);
    expect(rows.find((r) => r.rel === "a/x")!.open).toBe(true);
  });
});

describe("defaultLib", () => {
  const hello = (over: Partial<Hello>): Hello => ({
    v: 2,
    min: 1,
    app: "x",
    inbox: "收集箱",
    libs: [
      { uid: "u1", name: "一", offline: false },
      { uid: "u2", name: "二", offline: false },
      { uid: "u3", name: "三", offline: true },
    ],
    ...over,
  });
  it("最近目标的库离线时跳过", () => {
    const h = hello({ default: "u1" });
    expect(defaultLib(h, [{ lib: "u3", rel: "" }, { lib: "u2", rel: "a" }])).toBe("u2");
  });
  it("都没有时取 hello.default", () => {
    expect(defaultLib(hello({ default: "u2" }), [{ lib: "u3", rel: "" }, { lib: null, rel: "" }])).toBe("u2");
  });
  it("default 为 null（主机没有默认库）时取第一个在线库", () => {
    expect(defaultLib(hello({ default: null }), [{ lib: null, rel: "" }])).toBe("u1");
  });
  it("default 缺省取第一个在线库", () => {
    expect(defaultLib(hello({}), [])).toBe("u1");
  });
  it("最近目标是收集箱（lib 为 null）时按 hello.default 处理", () => {
    expect(defaultLib(hello({ default: "u2" }), [{ lib: null, rel: "" }, { lib: "u1", rel: "" }])).toBe("u2");
  });
  it("hello.default 离线时跳过收集箱项看下一项", () => {
    expect(defaultLib(hello({ default: "u3" }), [{ lib: null, rel: "" }, { lib: "u1", rel: "" }])).toBe("u1");
  });
  it("没有在线库返回 null", () => {
    expect(defaultLib(hello({ libs: [{ uid: "u3", name: "三", offline: true }] }), [])).toBeNull();
  });
});

describe("TreeCache", () => {
  const list: TreeList = { dirs: [], truncated: false };
  it("10 秒内复用，超时重取", async () => {
    let t = 0;
    const fetch = vi.fn(async () => list);
    const c = new TreeCache(fetch, () => t);
    await c.get("a");
    t = 9000;
    await c.get("a");
    expect(fetch).toHaveBeenCalledTimes(1);
    t = 11000;
    await c.get("a");
    expect(fetch).toHaveBeenCalledTimes(2);
  });
  it("不同库各取各的", async () => {
    const fetch = vi.fn(async () => list);
    const c = new TreeCache(fetch, () => 0);
    await c.get("a");
    await c.get("b");
    expect(fetch).toHaveBeenCalledTimes(2);
  });
  it("null 与抛错都不缓存", async () => {
    const fetch = vi.fn<(l: string) => Promise<TreeList | null>>().mockResolvedValueOnce(null).mockRejectedValueOnce(new Error("x")).mockResolvedValue(list);
    const c = new TreeCache(fetch, () => 0);
    expect(await c.get("a")).toBeNull();
    expect(await c.get("a")).toBeNull();
    expect(await c.get("a")).toBe(list);
    expect(fetch).toHaveBeenCalledTimes(3);
  });
  it("fetch 同步抛错后下一次 get 会重取", async () => {
    const fetch = vi
      .fn<(l: string) => Promise<TreeList | null>>()
      .mockImplementationOnce(() => {
        throw new Error("sync");
      })
      .mockResolvedValue(list);
    const c = new TreeCache(fetch, () => 0);
    expect(await c.get("a")).toBeNull();
    expect(await c.get("a")).toBe(list);
    expect(fetch).toHaveBeenCalledTimes(2);
  });
  it("并发 get 共用一次请求", async () => {
    const fetch = vi.fn(async () => list);
    const c = new TreeCache(fetch, () => 0);
    await Promise.all([c.get("a"), c.get("a")]);
    expect(fetch).toHaveBeenCalledTimes(1);
  });
});

describe("edgeDir", () => {
  const rect = { top: 100, bottom: 400 };
  it("上沿、下沿、中间", () => {
    expect(edgeDir(110, rect)).toBe(-1);
    expect(edgeDir(390, rect)).toBe(1);
    expect(edgeDir(250, rect)).toBe(0);
  });
  it("恰好 32 px 处不触发（严格小于 / 大于）", () => {
    expect(edgeDir(132, rect)).toBe(0);
    expect(edgeDir(131, rect)).toBe(-1);
    expect(edgeDir(368, rect)).toBe(0);
    expect(edgeDir(369, rect)).toBe(1);
  });
});

describe("validFolderName", () => {
  it.each(["CON", "con", "com1.txt", "LPT9", "a.", "a ", "a*b", "a/b", "a\\b", "a:b", "a?b", 'a"b', "a<b", "a>b", "a|b", ".", "..", "", "   ", ".glance", ".GLANCE", ".glance.", ".glance ", "node_modules", ".git", ".xxx", ".hidden", "a\u0001b", "a\tb", "a\u007fb", "\u0000"])(
    "拒绝 %j",
    (n) => expect(validFolderName(n)).toBe(false),
  );
  it.each(["谷歌商店", "CONx", "a.b", "COM0", "COM0.txt", "com10", "素材 2"])("接受 %j", (n) => expect(validFolderName(n)).toBe(true));
});
