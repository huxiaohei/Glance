// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Candidate } from "../shared/pageImages";
import { openCollectDialog } from "./collectDialog";

let root: ShadowRoot;
const cands: Candidate[] = [
  { src: "https://a/1.png", w: 200, h: 200 },
  { src: "https://a/2.png", w: 1600, h: 1200 },
  { src: "https://a/3.png", w: 800, h: 600 },
];
const targets = [
  { lib: null, rel: "" },
  { lib: "u1", rel: "cats" },
];
const q = (s: string) => root.querySelector(s) as HTMLElement;
const cards = () => Array.from(root.querySelectorAll<HTMLElement>("[data-card]"));
const primary = () => q("[data-action=collect]") as HTMLButtonElement;

function open(onCollect = vi.fn(async () => {}), tags = ["角色"]) {
  openCollectDialog(root, { items: cands, skipped: 5 }, { targets, tags, label: (t) => t.rel || "inbox", onCollect });
  return onCollect;
}

beforeEach(() => {
  (globalThis as any).chrome = { i18n: { getMessage: (k: string, s?: string | string[]) => [k, ...[s ?? []].flat()].join("|") } };
  root = document.createElement("div").attachShadow({ mode: "open" });
});

describe("openCollectDialog", () => {
  it("starts with nothing selected and the button disabled", () => {
    open();
    expect(cards()).toHaveLength(3);
    expect(primary().disabled).toBe(true);
  });

  it("shows the count of the selected cards", () => {
    open();
    cards()[0].click();
    cards()[2].click();
    expect(primary().textContent).toContain("2");
    expect(primary().disabled).toBe(false);
  });

  it("select all ticks every card", () => {
    open();
    q("[data-action=all]").click();
    expect(primary().textContent).toContain("3");
    expect(cards().every((c) => c.getAttribute("aria-pressed") === "true")).toBe(true);
  });

  it("sorts by size when toggled", () => {
    open();
    q("[data-action=sort]").click();
    expect(cards().map((c) => c.dataset.card)).toEqual(["https://a/2.png", "https://a/3.png", "https://a/1.png"]);
  });

  it("collect passes selected items, target and tags, then closes", () => {
    const onCollect = open();
    cards()[1].click();
    (q("[data-field=target]") as HTMLSelectElement).value = "1";
    q("[data-field=target]").dispatchEvent(new Event("change"));
    primary().click();
    expect(onCollect).toHaveBeenCalledWith([cands[1]], { lib: "u1", rel: "cats" }, ["角色"]);
    expect(root.querySelector(".backdrop")).toBeNull();
  });

  it("removing a tag chip and adding one is reflected", () => {
    const onCollect = open();
    cards()[0].click();
    (q("[data-tag='角色'] [data-action=untag]") as HTMLElement).click();
    const inp = q("[data-field=tag]") as HTMLInputElement;
    inp.value = "场景";
    inp.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    primary().click();
    expect(onCollect).toHaveBeenCalledWith([cands[0]], { lib: null, rel: "" }, ["场景"]);
  });

  it("Esc closes without collecting", () => {
    const onCollect = open();
    cards()[0].click();
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    expect(root.querySelector(".backdrop")).toBeNull();
    expect(onCollect).not.toHaveBeenCalled();
  });

  it("limits tags to 50 of at most 64 characters", () => {
    const onCollect = open(vi.fn(async () => {}), Array.from({ length: 60 }, (_, i) => `t${i}`));
    cards()[0].click();
    const inp = q("[data-field=tag]") as HTMLInputElement;
    inp.value = "x".repeat(100);
    inp.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    primary().click();
    const tags = (onCollect.mock.calls[0] as any)[2] as string[];
    expect(tags).toHaveLength(50);
    expect(tags.every((t) => t.length <= 64)).toBe(true);
  });
});
