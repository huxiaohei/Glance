import { describe, expect, it } from "vitest";
import { comparePaths, deriveList, dirTree, hasSize, toImageEntry, type ListOptions } from "./deriveList";

const e = (id: number, relPath: string, size = 1, mtimeMs = 0) => toImageEntry({ id, relPath, size, mtimeMs });
const base: ListOptions = { sort: "name", includeSubdirs: true, dirFilter: null, collapsed: new Set(), groupBy: "dir" };
const sample = [
  e(1, "b.png"), e(2, "a.png"),
  e(3, "魏国/曹操.png"), e(4, "蜀国/赵云 10.png"), e(5, "蜀国/赵云 2.png"),
  e(6, "蜀国/五虎/关羽.png"),
];

describe("deriveList", () => {
  it("拆出目录和文件名", () => {
    expect(e(6, "蜀国/五虎/关羽.png")).toMatchObject({ dir: "蜀国/五虎", name: "关羽.png" });
    expect(e(1, "b.png")).toMatchObject({ dir: "", name: "b.png" });
  });

  it("根目录在前，子目录自然排序，组内按文件名", () => {
    expect(deriveList(sample, base)).toEqual({
      ids: [2, 1, 5, 4, 6, 3],
      groupBy: "dir",
      groups: [
        { key: "", start: 0, count: 2, total: 2 },
        { key: "蜀国", start: 2, count: 2, total: 2 },
        { key: "蜀国/五虎", start: 4, count: 1, total: 1 },
        { key: "魏国", start: 5, count: 1, total: 1 },
      ],
    });
  });

  it("关闭包含子目录只留当前层", () => {
    expect(deriveList(sample, { ...base, includeSubdirs: false })).toEqual({
      ids: [2, 1], groupBy: "dir", groups: [{ key: "", start: 0, count: 2, total: 2 }],
    });
  });

  it("目录筛选包含其下级，且不误伤同前缀的兄弟目录", () => {
    const withSibling = [...sample, e(7, "蜀国备选/x.png")];
    expect(deriveList(withSibling, { ...base, dirFilter: "蜀国" }).ids).toEqual([5, 4, 6]);
    expect(deriveList(withSibling, { ...base, dirFilter: "蜀国", includeSubdirs: false }).ids).toEqual([5, 4]);
  });

  it("折叠的组保留标题但不出图", () => {
    expect(deriveList(sample, { ...base, collapsed: new Set(["蜀国"]) })).toEqual({
      ids: [2, 1, 6, 3],
      groupBy: "dir",
      groups: [
        { key: "", start: 0, count: 2, total: 2 },
        { key: "蜀国", start: 2, count: 0, total: 2 },
        { key: "蜀国/五虎", start: 2, count: 1, total: 1 },
        { key: "魏国", start: 3, count: 1, total: 1 },
      ],
    });
  });

  it("按时间和大小排序，新的、大的在前，相等时按文件名", () => {
    const xs = [e(1, "a.png", 5, 100), e(2, "b.png", 9, 300), e(3, "c.png", 9, 200), e(4, "d.png", 1, 300)];
    expect(deriveList(xs, { ...base, sort: "mtime" }).ids).toEqual([2, 4, 3, 1]);
    expect(deriveList(xs, { ...base, sort: "size" }).ids).toEqual([2, 3, 1, 4]);
  });

  it("没有图片时返回空列表而不是报错", () => {
    expect(deriveList([], base)).toEqual({ ids: [], groups: [], groupBy: "dir" });
    expect(deriveList([e(1, "子/a.png")], { ...base, includeSubdirs: false })).toEqual({ ids: [], groups: [], groupBy: "dir" });
  });
});

describe("dirTree", () => {
  it("目录树含中间目录，count 为直属，total 含下级", () => {
    expect(dirTree([...sample, e(8, "甲组/水军/子/周瑜.png")])).toEqual([
      { dir: "甲组", name: "甲组", depth: 0, count: 0, total: 1 },
      { dir: "甲组/水军", name: "水军", depth: 1, count: 0, total: 1 },
      { dir: "甲组/水军/子", name: "子", depth: 2, count: 1, total: 1 },
      { dir: "蜀国", name: "蜀国", depth: 0, count: 2, total: 3 },
      { dir: "蜀国/五虎", name: "五虎", depth: 1, count: 1, total: 1 },
      { dir: "魏国", name: "魏国", depth: 0, count: 1, total: 1 },
    ]);
  });
});

describe("dirTree 空目录", () => {
  it("dirTree 合并报来的空目录及其祖先，张数为 0", () => {
    const nodes = dirTree([e(1, "a/p.png")], ["a/empty", "z/y"]);
    expect(nodes.map((n) => [n.dir, n.total])).toEqual([["a", 1], ["a/empty", 0], ["z", 0], ["z/y", 0]]);
    expect(nodes.find((n) => n.dir === "a/empty")).toMatchObject({ name: "empty", depth: 1, count: 0 });
  });
});

describe("comparePaths", () => {
  it("逐段比较：父目录在前、子目录紧随，根最先", () => {
    expect(["蜀国/五虎", "蜀国 2", "蜀国", ""].sort(comparePaths)).toEqual(["", "蜀国", "蜀国/五虎", "蜀国 2"]);
  });

  it("deriveList 的分组顺序与之一致", () => {
    const list = deriveList(
      [e(1, "蜀国 2/a.png"), e(2, "蜀国/五虎/b.png"), e(3, "蜀国/c.png"), e(4, "d.png")],
      base,
    );
    expect(list.groups.map((g) => g.key)).toEqual(["", "蜀国", "蜀国/五虎", "蜀国 2"]);
    expect(dirTree([e(1, "蜀国 2/a.png"), e(2, "蜀国/五虎/b.png")]).map((n) => n.dir))
      .toEqual(["蜀国", "蜀国/五虎", "蜀国 2"]);
  });
});

describe("hasSize", () => {
  it("宽高都已知且为正才算有尺寸", () => {
    expect(hasSize(e(1, "a.png"))).toBe(false);
    expect(hasSize({ ...e(1, "a.png"), width: 0, height: 10 })).toBe(false);
    expect(hasSize({ ...e(1, "a.png"), width: 10, height: 0 })).toBe(false);
    expect(hasSize({ ...e(1, "a.png"), width: 10, height: 5 })).toBe(true);
  });
});

const off = () => -480; // UTC+8
const wall = (iso: string) => Date.parse(iso + "Z"); // 把墙上时间当 UTC 写
const shot = (id: number, relPath: string, iso: string) => ({ ...e(id, relPath), shotMs: wall(iso) });
// 北京 2026-11-03 11:00 对应的修改时间
const mtime1100 = Date.parse("2026-11-03T03:00:00Z");
const timed: ListOptions = { ...base, sort: "shotTime", offset: off };

describe("deriveList 拍摄时间排序", () => {
  it("shotTime 排序：有拍摄时间的与用修改时间的混排", () => {
    const xs = [
      shot(1, "a.jpg", "2026-11-03T10:00:00"),
      shot(2, "b.jpg", "2026-11-03T12:00:00"),
      e(3, "c.jpg", 1, mtime1100),
    ];
    expect(deriveList(xs, timed).ids).toEqual([2, 3, 1]);
  });

  it("shotTime 相同按文件名", () => {
    const xs = [shot(1, "b 10.jpg", "2026-11-03T10:00:00"), shot(2, "b 2.jpg", "2026-11-03T10:00:00"), shot(3, "a.jpg", "2026-11-03T10:00:00")];
    expect(deriveList(xs, timed).ids).toEqual([3, 2, 1]);
  });
});

describe("deriveList 按天分组", () => {
  const day: ListOptions = { ...base, groupBy: "day", offset: off };
  const midnight = [
    shot(1, "a.jpg", "2026-11-03T23:59:58"),
    shot(2, "b.jpg", "2026-11-03T23:59:59"),
    shot(3, "c.jpg", "2026-11-04T00:00:00"),
    shot(4, "d.jpg", "2026-11-04T00:00:01"),
  ];

  it("按天分组：跨午夜分两组", () => {
    expect(deriveList(midnight, day)).toEqual({
      ids: [4, 3, 2, 1],
      groupBy: "day",
      groups: [
        { key: "2026-11-04", start: 0, count: 2, total: 2 },
        { key: "2026-11-03", start: 2, count: 2, total: 2 },
      ],
    });
  });

  it("按天分组跨子目录合并", () => {
    const xs = [shot(1, "a/x.jpg", "2026-11-03T10:00:00"), shot(2, "b/y.jpg", "2026-11-03T11:00:00")];
    const l = deriveList(xs, day);
    expect(l.groups).toEqual([{ key: "2026-11-03", start: 0, count: 2, total: 2 }]);
    expect(l.ids).toEqual([2, 1]);
  });

  it("按天分组无视 opts.sort", () => {
    const a = deriveList(midnight, { ...day, sort: "name" });
    const b = deriveList(midnight, { ...day, sort: "shotTime" });
    expect(a).toEqual(b);
  });

  it("按天分组的折叠", () => {
    const l = deriveList(midnight, { ...day, collapsed: new Set(["2026-11-03"]) });
    expect(l.groups).toEqual([
      { key: "2026-11-04", start: 0, count: 2, total: 2 },
      { key: "2026-11-03", start: 2, count: 0, total: 2 },
    ]);
    expect(l.ids).toEqual([4, 3]);
  });

  it("按天分组时目录树筛选与包含子目录照常", () => {
    const xs = [
      shot(1, "a/x.jpg", "2026-11-03T10:00:00"),
      shot(2, "a/s/y.jpg", "2026-11-03T11:00:00"),
      shot(3, "b/z.jpg", "2026-11-04T09:00:00"),
    ];
    expect(deriveList(xs, { ...day, dirFilter: "a", includeSubdirs: false }).ids).toEqual([1]);
    expect(deriveList(xs, { ...day, dirFilter: "a" }).ids).toEqual([2, 1]);
  });

  it("按目录分组结果的 groupBy 字段为 dir", () => {
    expect(deriveList(sample, base).groupBy).toBe("dir");
  });
});

describe("deriveList：搜索相关的过滤、排序与分组", () => {
  const scored = (id: number, relPath: string, score?: number, dup?: number, w?: number, h?: number) =>
    ({ ...toImageEntry({ id, relPath, size: 1, mtimeMs: 0, score, dup }), width: w, height: h });

  it("toImageEntry 带上 score 与 dup", () => {
    expect(toImageEntry({ id: 1, relPath: "a.png", size: 1, mtimeMs: 0, score: 0.5, dup: 3 })).toMatchObject({ score: 0.5, dup: 3 });
    expect(toImageEntry({ id: 1, relPath: "a.png", size: 1, mtimeMs: 0 })).not.toHaveProperty("score");
  });

  it("filter 只留集合内的条目", () => {
    expect(deriveList(sample, { ...base, filter: new Set([1, 5]) }).ids).toEqual([1, 5]);
    expect(deriveList(sample, { ...base, filter: new Set() }).ids).toEqual([]);
  });

  it("相关度：分数降序，同分按文件名自然序；score 选项优先于条目自带的分数", () => {
    const items = [scored(1, "b.png", 0.5), scored(2, "a.png", 0.5), scored(3, "c.png", 0.9)];
    const opts = { ...base, sort: "relevance" as const, groupBy: "none" as const };
    expect(deriveList(items, opts).ids).toEqual([3, 2, 1]);
    expect(deriveList(items, { ...opts, score: new Map([[1, 1], [2, 0.1], [3, 0.2]]) }).ids).toEqual([1, 3, 2]);
  });

  it("相似度同样按分数降序", () => {
    const items = [scored(1, "a.png", 0.2), scored(2, "b.png", 0.8)];
    expect(deriveList(items, { ...base, sort: "similarity", groupBy: "none" }).ids).toEqual([2, 1]);
  });

  it("按目录分组且按分数排序时，组按组内最高分排", () => {
    const items = [scored(1, "a/x.png", 0.3), scored(2, "b/y.png", 0.9), scored(3, "a/z.png", 0.5), scored(4, "b/w.png", 0.1)];
    const out = deriveList(items, { ...base, sort: "relevance" });
    expect(out.groups.map((g) => g.key)).toEqual(["b", "a"]);
    expect(out.ids).toEqual([2, 4, 3, 1]);
  });

  it("按分数排序时一个组有几十万张也不抛错（组内最高分不靠展开参数求）", () => {
    const n = 300_000;
    const items = Array.from({ length: n }, (_, i) => scored(i + 1, `a/${i}.png`, i === 7 ? 2 : 0.5));
    items.push(scored(n + 1, "b/x.png", 1));
    const out = deriveList(items, { ...base, sort: "relevance" });
    expect(out.groups.map((g) => g.key)).toEqual(["a", "b"]);
  });

  it("none 只有一组，键为空串", () => {
    const out = deriveList(sample, { ...base, groupBy: "none" });
    expect(out.groupBy).toBe("none");
    expect(out.groups).toEqual([{ key: "", start: 0, count: 6, total: 6 }]);
    expect(out.ids).toEqual([2, 1, 6, 3, 5, 4]); // 整体按文件名排，不再按目录
  });

  it("dup：组号升序，组内按像素数降序", () => {
    const items = [
      scored(1, "a.png", undefined, 2, 10, 10), scored(2, "b.png", undefined, 1, 10, 10),
      scored(3, "c.png", undefined, 1, 20, 20), scored(4, "d.png", undefined, 10, 5, 5), scored(5, "e.png", undefined, 2, 30, 30),
    ];
    const out = deriveList(items, { ...base, groupBy: "dup" });
    expect(out.groups.map((g) => g.key)).toEqual(["1", "2", "10"]);
    expect(out.ids).toEqual([3, 2, 5, 1, 4]);
  });
});
