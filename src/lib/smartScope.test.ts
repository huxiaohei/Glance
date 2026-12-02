import { describe, expect, it } from "vitest";
import type { LibraryInfo, RootInfo, RootLib, SearchQuery, SearchScope } from "../ipc/types";
import { canSaveSmart, saveBlock, saveScope } from "./smartScope";

const root = (path: string, kind: RootInfo["kind"] = "folder"): RootInfo =>
  ({ generation: 1, kind, path, name: "x", recursive: true, focus: null }) as RootInfo;
const lib = (id: number, path: string): LibraryInfo =>
  ({ id, name: "库", path, count: 1, state: "ready", isDefault: false }) as LibraryInfo;
const inLib: RootLib[] = [{ id: 7, rel: "" }];

describe("saveScope", () => {
  it("全部素材库与指定库的范围原样保存", () => {
    expect(saveScope({ kind: "all" }, root("/r"), [], [])).toEqual({ kind: "all" });
    expect(saveScope({ kind: "lib", id: 3 }, root("/r"), [], [])).toEqual({ kind: "lib", id: 3 });
  });

  it("文件夹范围且根在库的子目录里：换成 lib + 相对目录", () => {
    expect(saveScope({ kind: "folder" }, root("/r/参考/角色/女"), inLib, [lib(7, "/r/参考")]))
      .toEqual({ kind: "lib", id: 7, dir: "角色/女" });
  });

  it("根就是库根：没有 dir；Windows 反斜杠与末尾分隔符也认", () => {
    expect(saveScope({ kind: "folder" }, root("/r/参考/"), inLib, [lib(7, "/r/参考")]))
      .toEqual({ kind: "lib", id: 7 });
    expect(saveScope({ kind: "folder" }, root("C:\\图\\库\\a\\b"), inLib, [lib(7, "C:\\图\\库")]))
      .toEqual({ kind: "lib", id: 7, dir: "a/b" });
  });

  it("文件夹范围且根不在库里：不能保存（null）", () => {
    expect(saveScope({ kind: "folder" }, root("/other"), [], [lib(7, "/r/参考")])).toBeNull();
  });
});

const q = (scope: SearchScope, over: Partial<SearchQuery> = {}): SearchQuery => ({ text: "", scope, ...over });

describe("canSaveSmart", () => {
  it("没有素材库参与时不能；文件夹范围要根在库里；全部 / 库范围或搜索会话可以", () => {
    expect(canSaveSmart(q({ kind: "folder" }), root("/p"), [])).toBe(false);
    expect(canSaveSmart(q({ kind: "folder" }), root("/p"), inLib)).toBe(true);
    expect(canSaveSmart(q({ kind: "folder" }), root("/p"), [{ id: 7, rel: "角色" }])).toBe(false);
    expect(canSaveSmart(q({ kind: "all" }), root("", "search"), [])).toBe(true);
  });

  it("带相似条件（图片编号或探针都只在这次运行有效）：不能保存，原因是 similar", () => {
    const byId = q({ kind: "all" }, { similar: { id: 3, label: "a.png" } });
    const byProbe = q({ kind: "all" }, { similar: { probe: 2, label: "" } });
    expect(canSaveSmart(byId, root("", "search"), [])).toBe(false);
    expect(canSaveSmart(byProbe, root("/p"), inLib)).toBe(false);
    expect(saveBlock(byId, root("", "search"), [])).toBe("similar");
    expect(saveBlock(q({ kind: "folder" }), root("/p"), [])).toBe("outside");
    expect(saveBlock(q({ kind: "all" }), root("", "search"), [])).toBeNull();
  });
});
