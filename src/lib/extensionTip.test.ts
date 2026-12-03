import { describe, expect, it } from "vitest";
import type { CollectorStatus } from "../ipc/types";
import { showExtensionTip } from "./extensionTip";

const base = {
  rootIsInbox: true,
  status: { state: "notInstalled" } as CollectorStatus,
  storeReady: { chrome: true, edge: false },
  enabled: true,
};

describe("showExtensionTip", () => {
  it("shows only when inbox, notInstalled, a store is ready and enabled", () => {
    expect(showExtensionTip(base)).toBe(true);
    expect(showExtensionTip({ ...base, storeReady: { chrome: false, edge: true } })).toBe(true);
  });
  it("hidden outside the inbox", () => expect(showExtensionTip({ ...base, rootIsInbox: false })).toBe(false));
  it("hidden when disabled", () => expect(showExtensionTip({ ...base, enabled: false })).toBe(false));
  it("hidden while status unknown", () => expect(showExtensionTip({ ...base, status: null })).toBe(false));
  it("hidden when no store is ready", () =>
    expect(showExtensionTip({ ...base, storeReady: { chrome: false, edge: false } })).toBe(false));
  it("hidden for other states", () => {
    const others = [
      { state: "needsRepair", reason: "transient" },
      { state: "outdated" },
      { state: "connected", lastSeenMs: 1, ext: "1" },
      { state: "noBrowser" },
    ] as unknown as CollectorStatus[];
    for (const status of others) expect(showExtensionTip({ ...base, status })).toBe(false);
  });
});
