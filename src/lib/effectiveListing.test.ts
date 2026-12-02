import { describe, expect, it } from "vitest";
import type { GroupBy, SortKey } from "./deriveList";
import { effectiveListing, needsShotTime } from "./effectiveListing";

const run = (sort: SortKey, groupBy: GroupBy, metaReady: boolean) =>
  effectiveListing({ sort, groupBy, fallbackSort: "size", metaReady });

describe("effectiveListing", () => {
  it.each(["name", "mtime", "size"] as const)("%s + 目录：原样，不论读没读完", (s) => {
    expect(run(s, "dir", false)).toEqual({ sort: s, groupBy: "dir" });
    expect(run(s, "dir", true)).toEqual({ sort: s, groupBy: "dir" });
  });
  it("拍摄时间 + 目录：读完才生效，之前沿用 fallbackSort", () => {
    expect(run("shotTime", "dir", true)).toEqual({ sort: "shotTime", groupBy: "dir" });
    expect(run("shotTime", "dir", false)).toEqual({ sort: "size", groupBy: "dir" });
  });
  it("按天 + 读完：排序固定为拍摄时间", () => {
    for (const s of ["name", "mtime", "size", "shotTime"] as const)
      expect(run(s, "day", true)).toEqual({ sort: "shotTime", groupBy: "day" });
  });
  it("按天 + 没读完：排序为文件名 / 修改时间 / 大小时原样，分组退回目录", () => {
    for (const s of ["name", "mtime", "size"] as const)
      expect(run(s, "day", false)).toEqual({ sort: s, groupBy: "dir" });
  });
  it("按天 + 拍摄时间 + 没读完：用 fallbackSort，分组退回目录", () => {
    expect(run("shotTime", "day", false)).toEqual({ sort: "size", groupBy: "dir" });
  });
});

describe("needsShotTime", () => {
  it("排序为拍摄时间或按天分组时需要", () => {
    expect(needsShotTime("shotTime", "dir")).toBe(true);
    expect(needsShotTime("name", "day")).toBe(true);
    expect(needsShotTime("name", "dir")).toBe(false);
  });
});

describe("effectiveListing：搜索专用的排序与分组", () => {
  it.each([false, true])("相关度 / 相似度与不分组、按组不依赖拍摄时间（metaReady=%s）", (ready) => {
    expect(effectiveListing({ sort: "relevance", groupBy: "none", fallbackSort: "size", metaReady: ready }))
      .toEqual({ sort: "relevance", groupBy: "none" });
    expect(effectiveListing({ sort: "similarity", groupBy: "dup", fallbackSort: "size", metaReady: ready }))
      .toEqual({ sort: "similarity", groupBy: "dup" });
    expect(needsShotTime("relevance", "none")).toBe(false);
  });
});
