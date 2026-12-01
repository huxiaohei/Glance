import { describe, expect, it } from "vitest";
import { connState } from "./conn";
import type { Hello } from "./proto";

const h: Hello = { v: 1, min: 1, app: "1", inbox: "I", libs: [] };
describe("connState", () => {
  it("各方向", () => {
    expect(connState(null)).toBe("noHost");
    expect(connState(null, "disconnected")).toBe("noHost");
    expect(connState(null, "version")).toBe("extOld");
    expect(connState({ ...h, v: 0 })).toBe("hostOld");
    expect(connState({ ...h, min: 2 })).toBe("extOld");
    expect(connState(h)).toBe("ok");
  });
});
