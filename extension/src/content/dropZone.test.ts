// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Target } from "../shared/targets";
import { installDropZone } from "./dropZone";

const targets: Target[] = [
  { lib: null, rel: "" },
  { lib: "u1", rel: "角色" },
  { lib: "u2", rel: "" },
];
let root: ShadowRoot;
let onDrop: ReturnType<typeof vi.fn>;
let off: () => void;
const flush = () => new Promise((r) => setTimeout(r, 0));
const items = () => root.querySelectorAll("[data-target]");

beforeEach(() => {
  document.body.innerHTML = '<img id="i" src="https://x.test/a.png"><p id="p">text</p>';
  root = document.createElement("div").attachShadow({ mode: "open" });
  onDrop = vi.fn();
  off?.();
  off = installDropZone(document, root, async () => targets, onDrop as any, undefined, { allowUntrusted: true });
});

describe("installDropZone", () => {
  it("shows 3 items when an image is dragged and drops on the second", async () => {
    document.getElementById("i")!.dispatchEvent(new Event("dragstart", { bubbles: true }));
    await flush();
    expect(items()).toHaveLength(3);
    const ev = new Event("drop", { bubbles: true, cancelable: true });
    items()[1].dispatchEvent(ev);
    expect(ev.defaultPrevented).toBe(true);
    expect(onDrop).toHaveBeenCalledWith("https://x.test/a.png", targets[1]);
    expect(items()).toHaveLength(0);
  });

  it("dragend hides it without collecting", async () => {
    document.getElementById("i")!.dispatchEvent(new Event("dragstart", { bubbles: true }));
    await flush();
    document.getElementById("i")!.dispatchEvent(new Event("dragend", { bubbles: true }));
    expect(items()).toHaveLength(0);
    expect(onDrop).not.toHaveBeenCalled();
  });

  it("Esc hides it without collecting", async () => {
    document.getElementById("i")!.dispatchEvent(new Event("dragstart", { bubbles: true }));
    await flush();
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    expect(items()).toHaveLength(0);
    expect(onDrop).not.toHaveBeenCalled();
  });

  it("dragend before targets arrive: never shows", async () => {
    const img = document.getElementById("i")!;
    img.dispatchEvent(new Event("dragstart", { bubbles: true }));
    img.dispatchEvent(new Event("dragend", { bubbles: true }));
    await flush();
    expect(items()).toHaveLength(0);
  });

  it("ignores text drags", async () => {
    document.getElementById("p")!.dispatchEvent(new Event("dragstart", { bubbles: true }));
    await flush();
    expect(items()).toHaveLength(0);
  });

  it("collapses when the pointer leaves the window", async () => {
    document.getElementById("i")!.dispatchEvent(new Event("dragstart", { bubbles: true }));
    await flush();
    const ev = new Event("dragleave", { bubbles: true }) as any;
    ev.relatedTarget = null;
    ev.clientX = -1;
    ev.clientY = 50;
    document.body.dispatchEvent(ev);
    expect(items()).toHaveLength(0);
    expect(onDrop).not.toHaveBeenCalled();
  });

  it("collapses on a drop elsewhere in the page", async () => {
    document.getElementById("i")!.dispatchEvent(new Event("dragstart", { bubbles: true }));
    await flush();
    document.getElementById("p")!.dispatchEvent(new Event("drop", { bubbles: true }));
    expect(items()).toHaveLength(0);
    expect(onDrop).not.toHaveBeenCalled();
  });

  it("ignores untrusted dragstart in production mode", async () => {
    off();
    off = installDropZone(document, root, async () => targets, onDrop as any);
    document.getElementById("i")!.dispatchEvent(new Event("dragstart", { bubbles: true }));
    await flush();
    expect(items()).toHaveLength(0);
  });
});
