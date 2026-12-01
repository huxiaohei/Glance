import { describe, expect, it } from "vitest";
import { ensureTab, isRateLimit } from "./capture";

const fake = (tab: object) => ((globalThis as any).chrome = { tabs: { get: async () => tab } });

describe("ensureTab", () => {
  it("passes for the active tab in the same window", async () => {
    fake({ active: true, windowId: 7 });
    await expect(ensureTab(1, 7)).resolves.toBeUndefined();
  });
  it("aborts when the tab is no longer active", async () => {
    fake({ active: false, windowId: 7 });
    await expect(ensureTab(1, 7)).rejects.toThrow("tabChanged");
  });
  it("aborts when the tab moved to another window", async () => {
    fake({ active: true, windowId: 8 });
    await expect(ensureTab(1, 7)).rejects.toThrow("tabChanged");
  });
});

describe("isRateLimit", () => {
  it("only matches the rate-limit error", () => {
    expect(isRateLimit(new Error("This request exceeds the MAX_CAPTURE_VISIBLE_TAB_CALLS_PER_SECOND quota."))).toBe(true);
    expect(isRateLimit(new Error("No active tab"))).toBe(false);
  });
});
