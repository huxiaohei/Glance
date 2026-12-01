import { describe, expect, it } from "vitest";
import { sanitizeTags } from "./tags";

describe("sanitizeTags", () => {
  it("trims, drops empty and duplicates, ignores non-strings", () => {
    expect(sanitizeTags([" a ", "", "  ", "a", "b", 3 as any])).toEqual(["a", "b"]);
  });
  it("caps each tag at 64 code points", () => {
    const t = "😀".repeat(100);
    expect(Array.from(sanitizeTags([t])[0])).toHaveLength(64);
  });
  it("caps the list at 50", () => {
    expect(sanitizeTags(Array.from({ length: 80 }, (_, i) => `t${i}`))).toHaveLength(50);
  });
});
