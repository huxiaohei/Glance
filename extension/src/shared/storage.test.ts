import { beforeEach, describe, expect, it } from "vitest";
import { stubChrome } from "../background/chromeStub";
import { getDragPanel, setDragPanel } from "./storage";

let h: ReturnType<typeof stubChrome>;
beforeEach(() => {
  h = stubChrome();
});

describe("dragPanel", () => {
  it("defaults to true", async () => {
    expect(await getDragPanel()).toBe(true);
  });
  it("stores false and true", async () => {
    await setDragPanel(false);
    expect(h.store.dragPanel).toBe(false);
    expect(await getDragPanel()).toBe(false);
    await setDragPanel(true);
    expect(await getDragPanel()).toBe(true);
  });
  it("non-boolean stored value falls back to true", async () => {
    h.store.dragPanel = "x";
    expect(await getDragPanel()).toBe(true);
  });
});
