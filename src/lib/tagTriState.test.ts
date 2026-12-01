import { describe, expect, it } from "vitest";
import type { AnnotBrief } from "../ipc/types";
import { tagStates } from "./tagTriState";

describe("tagStates", () => {
  it("两张都有的是 all，只有一张有的是 some；按大小写折叠合并，用第一次出现的写法", () => {
    const map = new Map<number, AnnotBrief>([
      [1, { id: 1, tags: ["角色", "UI"] }],
      [2, { id: 2, tags: ["ui", "场景"] }],
    ]);
    expect(tagStates([1, 2], map)).toEqual([
      { name: "角色", state: "some" },
      { name: "UI", state: "all" },
      { name: "场景", state: "some" },
    ]);
  });

  it("没有标注的图算没有标签", () => {
    const map = new Map<number, AnnotBrief>([[1, { id: 1, tags: ["a"] }]]);
    expect(tagStates([1, 2], map)).toEqual([{ name: "a", state: "some" }]);
    expect(tagStates([], map)).toEqual([]);
  });
});
