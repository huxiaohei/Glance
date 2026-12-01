import { describe, expect, it } from "vitest";
import { isCollectFromMsg, isShotMsg } from "./popupMsgs";

const t = { lib: null, rel: "" };
describe("popup 消息校验", () => {
  it("shot", () => {
    expect(isShotMsg({ type: "glance:shot", mode: "full", target: t })).toBe(true);
    expect(isShotMsg({ type: "glance:shot", mode: "x", target: t })).toBe(false);
    expect(isShotMsg({ type: "glance:shot", mode: "full", target: { lib: 1, rel: "" } })).toBe(false);
    expect(isShotMsg({ type: "glance:shot", mode: "full" })).toBe(false);
    expect(isShotMsg(null)).toBe(false);
  });
  it("collectPageFrom", () => {
    expect(isCollectFromMsg({ type: "glance:collectPageFrom", target: { lib: "u", rel: "a" } })).toBe(true);
    expect(isCollectFromMsg({ type: "glance:collectPageFrom", target: { lib: "u" } })).toBe(false);
    expect(isCollectFromMsg({ type: "glance:collectPageFrom" })).toBe(false);
  });
});
