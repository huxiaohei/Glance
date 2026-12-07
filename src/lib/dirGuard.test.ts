import { describe, expect, it } from "vitest";
import { dirGuard } from "./dirGuard";

describe("dirGuard", () => {
  it.each([
    ["lib", [{ id: 1, rel: "lib" }], null, "library"],
    ["a", [{ id: 1, rel: "a/b/lib" }], null, "containsLibrary"],
    ["收集箱", [{ id: 1, rel: "" }], "收集箱", "inbox"],
    ["a", [], "a/收集箱", "inbox"],
    ["x", [{ id: 1, rel: "" }], "收集箱", null],
    ["", [], null, "library"],
  ] as const)("dirGuard(%s)", (dir, libs, inbox, want) => expect(dirGuard(dir, [...libs], inbox)).toBe(want));
});
