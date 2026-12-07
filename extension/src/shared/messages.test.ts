import { describe, expect, it } from "vitest";
import { isRevealToken, safeThumb } from "./messages";

describe("isRevealToken", () => {
  it("accepts 1..=64 hex chars only", () => {
    expect(isRevealToken("ab")).toBe(true);
    expect(isRevealToken("a".repeat(32))).toBe(true);
    expect(isRevealToken("a".repeat(64))).toBe(true);
    for (const bad of ["", "a".repeat(65), "xyz", "ab cd", "../a", 12, null, undefined]) expect(isRevealToken(bad)).toBe(false);
  });
});

describe("safeThumb", () => {
  it("only http, https and data:image", () => {
    expect(safeThumb("https://a/b.png")).toBe("https://a/b.png");
    expect(safeThumb("HTTP://a")).toBe("HTTP://a");
    expect(safeThumb("data:image/png;base64,AA")).toBe("data:image/png;base64,AA");
    for (const bad of ["blob:x", "javascript:1", "data:text/html,x", "file:///x", "ftp://a"]) expect(safeThumb(bad)).toBeUndefined();
  });
});
