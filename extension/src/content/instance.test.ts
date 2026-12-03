// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { claimInstance, HOST_ATTR } from "./instance";

describe("claimInstance", () => {
  it("第一份页面脚本拿到", () => {
    expect(claimInstance({}, () => true)).toBe(true);
  });

  it("已有一份活着的：补注入的那份什么也不做", () => {
    const g = {};
    expect(claimInstance(g, () => true)).toBe(true);
    expect(claimInstance(g, () => true)).toBe(false);
  });

  it("原来那份已失效（扩展更新后留下的）：新的一份接手，并清掉旧界面", () => {
    const g = {};
    let oldAlive = true;
    expect(claimInstance(g, () => oldAlive)).toBe(true);
    const stale = document.createElement("div");
    stale.setAttribute(HOST_ATTR, "");
    document.documentElement.append(stale);
    oldAlive = false;
    expect(claimInstance(g, () => true, document)).toBe(true);
    expect(document.querySelector(`[${HOST_ATTR}]`)).toBeNull();
  });
});
