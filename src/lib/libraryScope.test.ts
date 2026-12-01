import { describe, expect, it } from "vitest";
import { libraryOf } from "./libraryScope";

describe("libraryOf", () => {
  it("空相对路径命中一切", () => {
    expect(libraryOf("a/b.png", [{ id: 1, rel: "" }])).toBe(1);
  });
  it("按目录前缀命中", () => {
    const libs = [{ id: 2, rel: "参考/角色" }];
    expect(libraryOf("参考/角色/x.png", libs)).toBe(2);
    expect(libraryOf("参考/角色设计/x.png", libs)).toBeNull();
    expect(libraryOf("其他/x.png", libs)).toBeNull();
  });
  it("没有素材库时为 null", () => {
    expect(libraryOf("x.png", [])).toBeNull();
  });
});
