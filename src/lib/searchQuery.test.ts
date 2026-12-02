import { beforeEach, describe, expect, it, vi } from "vitest";
import { setLanguage } from "../i18n";
import type { RootInfo, SearchQuery } from "../ipc/types";
import {
  chips, clockNow, defaultScope, emptyQuery, hasText, isEmpty, removeChip, sameQuery, setCond, stripHashTag,
} from "./searchQuery";

const q = (over: Partial<SearchQuery> = {}): SearchQuery => ({ ...emptyQuery({ kind: "all" }), ...over });
const root = (kind: "folder" | "search"): RootInfo =>
  ({ generation: 1, kind, path: "/r", name: "r", recursive: true, focus: null });

beforeEach(() => setLanguage("zh-CN"));

describe("emptyQuery / isEmpty / hasText", () => {
  it("空查询只有文字与范围", () => {
    expect(emptyQuery({ kind: "folder" })).toEqual({ text: "", scope: { kind: "folder" } });
    expect(isEmpty(emptyQuery({ kind: "all" }))).toBe(true);
  });
  it("有文字或任一条件即非空；仅空白文字算空", () => {
    expect(isEmpty(q({ text: "  " }))).toBe(true);
    expect(hasText(q({ text: "  " }))).toBe(false);
    expect(hasText(q({ text: "猫" }))).toBe(true);
    expect(isEmpty(q({ rating: { none: true } }))).toBe(false);
    expect(isEmpty(q({ text: "猫" }))).toBe(false);
  });
  it("空壳条件（空 more、空数组、不限的范围）不算条件", () => {
    expect(isEmpty(q({ more: {}, formats: [], size: { short: [null, null] } }))).toBe(true);
    expect(isEmpty(q({ more: { alpha: false } }))).toBe(true);
  });
});

describe("chips", () => {
  it("标签", () => {
    const c = chips(q({ tags: { names: ["角色", "场景"], mode: "all" } }));
    expect(c).toEqual([{ key: "tags", label: "标签：角色、场景" }]);
    expect(chips(q({ tags: { names: ["角色", "场景"], mode: "any" } }))[0].label).toBe("标签（任一）：角色、场景");
    expect(chips(q({ tags: { none: true } }))[0].label).toBe("没有标签");
  });
  it("颜色带 color，预设用显示名、十六进制用原值", () => {
    const c = chips(q({
      colors: [
        { target: { preset: "rose" }, closeness: 0.5, minShare: 0.1 },
        { target: { hex: "#e0457b" }, closeness: 0.5, minShare: 0.25 },
      ],
    }));
    expect(c.map((x) => x.key)).toEqual(["color:0", "color:1"]);
    expect(c[0].label).toBe("颜色：玫红 ≥ 10%");
    expect(c[0].color).toBe("#E0457B");
    expect(c[1].label).toBe("颜色：#E0457B ≥ 25%");
    expect(c[1].color).toBe("#e0457b");
  });
  it("方向", () => {
    expect(chips(q({ orient: { shape: "portrait" } }))[0].label).toBe("方向：竖图");
    expect(chips(q({ orient: { ratio: "16:9" } }))[0].label).toBe("方向：16:9");
  });
  it("相似：文件名、剪贴板（空 label 走文案）", () => {
    expect(chips(q({ similar: { id: 3, label: "a.png" } }))[0]).toEqual({ key: "similar", label: "与 a.png 相似" });
    expect(chips(q({ similar: { probe: 2, label: "" } }))[0].label).toBe("与剪贴板图片相似");
    expect(chips(q({ similar: { probe: 2, label: "b.jpg" } }))[0].label).toBe("与 b.jpg 相似");
  });
  it("格式、星级、尺寸、时间、更多", () => {
    expect(chips(q({ formats: ["jpeg", "heic"] }))[0].label).toBe("格式：JPEG、HEIC");
    expect(chips(q({ rating: { min: 3 } }))[0].label).toBe("星级：≥ 3");
    expect(chips(q({ rating: { none: true } }))[0].label).toBe("没有星级");
    expect(chips(q({ size: { short: [1080, null] } }))[0].label).toBe("最短边：≥ 1080");
    expect(chips(q({ size: { long: [null, 512] } }))[0].label).toBe("最长边：≤ 512");
    expect(chips(q({ size: { short: [100, 200] } }))[0].label).toBe("最短边：100–200");
    expect(chips(q({ time: { field: "shot", preset: "7d" } }))[0].label).toBe("拍摄时间：最近 7 天");
    expect(chips(q({ time: { field: "mtime", from: "2024-01-01", to: null } }))[0].label).toBe("修改时间：2024-01-01 起");
    expect(chips(q({ time: { field: "collected", from: "2024-01-01", to: "2024-02-01" } }))[0].label)
      .toBe("收集时间：2024-01-01 – 2024-02-01");
    expect(chips(q({ more: { alpha: true, gps: true } })).map((x) => x.label)).toEqual(["带透明", "有拍摄位置"]);
    expect(chips(q({ more: { domains: ["a.com"] } }))[0].label).toBe("来源网站：a.com");
    expect(chips(q({ more: { bytes: [1024, null] } }))[0].label).toBe("文件大小：≥ 1.0 KB");
  });
  it("文字与范围不是胶囊；英文走英文文案", () => {
    expect(chips(q({ text: "猫" }))).toEqual([]);
    setLanguage("en");
    expect(chips(q({ similar: { id: 3, label: "a.png" } }))[0].label).toBe("Similar to a.png");
    expect(chips(q({ similar: { probe: 1, label: "" } }))[0].label).toBe("Similar to clipboard image");
  });
});

describe("removeChip / setCond", () => {
  it("去掉全部胶囊后 isEmpty", () => {
    let v = q({
      tags: { none: true },
      colors: [{ target: { hex: "#fff" }, closeness: 0.5, minShare: 0.1 }],
      more: { alpha: true, ai: true },
      similar: { id: 1, label: "a" },
      time: { field: "shot", preset: "today" },
      size: { short: [1, null], long: [null, 9] },
    });
    for (const c of chips(v)) v = removeChip(v, c.key);
    expect(isEmpty(v)).toBe(true);
    expect(v).toEqual({ text: "", scope: { kind: "all" } });
  });
  it("去掉一个颜色保留其余；去掉最后一个 more 字段时整个 more 消失", () => {
    const v = q({
      colors: [
        { target: { hex: "#111" }, closeness: 0.5, minShare: 0.1 },
        { target: { hex: "#222" }, closeness: 0.5, minShare: 0.1 },
      ],
      more: { alpha: true },
    });
    const a = removeChip(v, "color:0");
    expect(a.colors).toEqual([v.colors![1]]);
    expect(removeChip(a, "color:0").colors).toBeUndefined();
    expect(removeChip(v, "alpha").more).toBeUndefined();
  });
  it("setCond 合并；值为 undefined 即去掉该条件；不改原对象", () => {
    const v = q({ rating: { min: 2 } });
    const a = setCond(v, { tags: { none: true }, rating: undefined });
    expect(a).toEqual({ text: "", scope: { kind: "all" }, tags: { none: true } });
    expect(v.rating).toEqual({ min: 2 });
    expect("rating" in a).toBe(false);
  });
});

describe("sameQuery", () => {
  it("键顺序无关，内容不同则不等", () => {
    const a: SearchQuery = { text: "x", scope: { kind: "lib", id: 1, dir: "a" }, rating: { min: 3 } };
    const b: SearchQuery = { rating: { min: 3 }, scope: { dir: "a", id: 1, kind: "lib" }, text: "x" };
    expect(sameQuery(a, b)).toBe(true);
    expect(sameQuery(a, { ...b, text: "y" })).toBe(false);
    expect(sameQuery(a, { ...b, rating: undefined })).toBe(false);
  });
});

describe("defaultScope", () => {
  it("根在库里（rel 为空）或是搜索会话 → 全部素材库", () => {
    expect(defaultScope(root("folder"), [{ id: 1, rel: "" }])).toEqual({ kind: "all" });
    expect(defaultScope(root("search"), [])).toEqual({ kind: "all" });
  });
  it("否则当前文件夹（根只是包含某个库不算）", () => {
    expect(defaultScope(root("folder"), [])).toEqual({ kind: "folder" });
    expect(defaultScope(root("folder"), [{ id: 1, rel: "lib" }])).toEqual({ kind: "folder" });
    expect(defaultScope(null, [])).toEqual({ kind: "folder" });
  });
});

describe("stripHashTag", () => {
  it("去掉末尾正在输入的 #片段", () => {
    expect(stripHashTag("赛博 #角", "角色")).toBe("赛博");
    expect(stripHashTag("#角", "角色")).toBe("");
    expect(stripHashTag("赛博 #", "角色")).toBe("赛博");
  });
  it("只去最后一个；没有 # 片段原样返回", () => {
    expect(stripHashTag("a #b #c", "c")).toBe("a #b");
    expect(stripHashTag("赛博", "角色")).toBe("赛博");
    expect(stripHashTag("a#b", "b")).toBe("a#b");
  });
});

describe("clockNow", () => {
  it("偏移取当地比 UTC 快的分钟数（与 getTimezoneOffset 反号）", () => {
    vi.useFakeTimers();
    vi.setSystemTime(1_700_000_000_000);
    const spy = vi.spyOn(Date.prototype, "getTimezoneOffset").mockReturnValue(-480);
    expect(clockNow()).toEqual({ nowMs: 1_700_000_000_000, tzOffsetMin: 480 });
    spy.mockReturnValue(300);
    expect(clockNow().tzOffsetMin).toBe(-300);
    spy.mockReturnValue(0);
    expect(Object.is(clockNow().tzOffsetMin, 0)).toBe(true);
    spy.mockRestore();
    vi.useRealTimers();
  });
});

describe("空状态不算条件（弹层会造出这些状态）", () => {
  it("标签名单为空、时间两端都不限：没有胶囊、查询仍算空", () => {
    const a = q({ tags: { names: [], mode: "all" } });
    expect(chips(a)).toEqual([]);
    expect(isEmpty(a)).toBe(true);
    const b = q({ time: { field: "shot", from: null, to: null } });
    expect(chips(b)).toEqual([]);
    expect(isEmpty(b)).toBe(true);
  });
  it("setCond 把这两种空状态直接去掉", () => {
    expect(setCond(q(), { tags: { names: [], mode: "any" } }).tags).toBeUndefined();
    expect(setCond(q(), { time: { field: "mtime", from: null, to: null } }).time).toBeUndefined();
    expect(setCond(q(), { tags: { none: true } }).tags).toEqual({ none: true });
    expect(setCond(q(), { time: { field: "mtime", from: "2024-01-01", to: null } }).time).toBeDefined();
    expect(setCond(q(), { time: { field: "mtime", preset: "7d" } }).time).toBeDefined();
  });
});

describe("setCond 清掉条件里的空子项", () => {
  it("尺寸的空范围、更多里的空范围与空名单不留下", () => {
    expect(setCond(q(), { size: { short: [null, null], long: [null, 9] } }).size).toEqual({ long: [null, 9] });
    expect(setCond(q(), { size: { short: [null, null] } }).size).toBeUndefined();
    const m = setCond(q(), { more: { alpha: true, bytes: [null, null], cameras: [], domains: [] } }).more;
    expect(m).toEqual({ alpha: true });
    expect(setCond(q(), { more: { cameras: [] } }).more).toBeUndefined();
  });
});
