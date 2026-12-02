import { describe, expect, it } from "vitest";
import type { RootInfo } from "../ipc/types";
import { isSearchRoot } from "./rootKind";

const r = (kind: RootInfo["kind"]): RootInfo => ({ generation: 1, kind, path: "", name: "n", recursive: true, focus: null });

describe("rootKind", () => {
  it("isSearchRoot：只有 kind 为 search 才为真，空值为假", () => {
    expect(isSearchRoot(r("search"))).toBe(true);
    expect(isSearchRoot(r("folder"))).toBe(false);
    expect(isSearchRoot(null)).toBe(false);
    expect(isSearchRoot(undefined)).toBe(false);
  });
});
