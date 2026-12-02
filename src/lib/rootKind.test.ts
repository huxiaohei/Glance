import { describe, expect, it } from "vitest";
import type { RootInfo } from "../ipc/types";
import { isSearchRoot, stashedRoot } from "./rootKind";

const r = (kind: RootInfo["kind"]): RootInfo => ({ generation: 1, kind, path: "", name: "n", recursive: true, focus: null });

describe("rootKind", () => {
  it("isSearchRoot：只有 kind 为 search 才为真，空值为假", () => {
    expect(isSearchRoot(r("search"))).toBe(true);
    expect(isSearchRoot(r("folder"))).toBe(false);
    expect(isSearchRoot(null)).toBe(false);
    expect(isSearchRoot(undefined)).toBe(false);
  });
  it("stashedRoot：暂存里有 root 才取出，其余（含 unknown）为 null", () => {
    expect(stashedRoot({ root: r("folder") })?.name).toBe("n");
    expect(stashedRoot(null)).toBeNull();
    expect(stashedRoot(42)).toBeNull();
    expect(stashedRoot({})).toBeNull();
  });
});
