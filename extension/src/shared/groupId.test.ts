import { afterEach, describe, expect, it, vi } from "vitest";
import { newGroupId } from "./groupId";

afterEach(() => vi.unstubAllGlobals());

describe("newGroupId", () => {
  it("works without randomUUID (insecure context)", () => {
    vi.stubGlobal("crypto", { getRandomValues: (a: Uint8Array) => (a.fill(171), a) });
    expect(newGroupId()).toBe("ab".repeat(16));
  });
  it("uses randomUUID when present", () => {
    vi.stubGlobal("crypto", { randomUUID: () => "x" });
    expect(newGroupId()).toBe("x");
  });
});
