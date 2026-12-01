import { describe, expect, it } from "vitest";
import { normalizeTag, suggestTags, tagKey } from "./tagSuggest";

const all = [
  { name: "角色", count: 412, depth: 0 },
  { name: "主角色调", count: 9, depth: 0 },
  { name: "角色/女性", count: 168, depth: 1 },
];

describe("suggestTags", () => {
  it("前缀匹配在前、包含匹配在后，各自按次数降序，末尾是新建", () => {
    expect(suggestTags("角", all, [])).toEqual([
      { name: "角色", isNew: false },
      { name: "角色/女性", isNew: false },
      { name: "主角色调", isNew: false },
      { name: "角", isNew: true },
    ]);
  });

  it("全角与大小写折叠后同键时没有新建项", () => {
    const r = suggestTags("ＵＩ", [{ name: "ui", count: 3, depth: 0 }], []);
    expect(r).toEqual([{ name: "ui", isNew: false }]);
  });

  it("exclude 里的不出现，也不当作新建", () => {
    expect(suggestTags("角色", all, ["角色"]).map((s) => s.name)).toEqual(["角色/女性", "主角色调"]);
    expect(suggestTags("ui", [], ["UI"])).toEqual([]);
  });

  it("空输入没有提示；limit 限制已有标签的条数", () => {
    expect(suggestTags("  ", all, [])).toEqual([]);
    expect(suggestTags("角", all, [], 1)).toEqual([
      { name: "角色", isNew: false },
      { name: "角", isNew: true },
    ]);
  });
});

describe("tagKey / normalizeTag", () => {
  it("与后端相同的折叠", () => {
    expect(tagKey("ＵＩ　Kit")).toBe(tagKey("ui kit"));
    expect(tagKey("角色")).not.toBe(tagKey("角色/女性"));
  });
  it("按 / 分段去空白，超过 64 字为 null", () => {
    expect(normalizeTag(" 角色 / 女性 /")).toBe("角色/女性");
    expect(normalizeTag("   ")).toBeNull();
    expect(normalizeTag("a".repeat(65))).toBeNull();
  });
});
