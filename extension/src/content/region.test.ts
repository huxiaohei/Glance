// @vitest-environment jsdom
import { beforeEach, describe, expect, it } from "vitest";
import { selectRegion } from "./region";

let root: ShadowRoot;
const mouse = (el: Element | Document, type: string, x: number, y: number) =>
  el.dispatchEvent(new MouseEvent(type, { clientX: x, clientY: y, bubbles: true, composed: true, button: 0 }));
const overlay = () => root.querySelector(".region") as HTMLElement;

beforeEach(() => {
  document.body.replaceChildren();
  const host = document.createElement("div");
  document.body.append(host);
  root = host.attachShadow({ mode: "open" });
});

describe("selectRegion", () => {
  it("returns the dragged rectangle", async () => {
    const p = selectRegion(root);
    mouse(overlay(), "mousedown", 10, 20);
    mouse(overlay(), "mousemove", 110, 70);
    mouse(overlay(), "mouseup", 110, 70);
    expect(await p).toEqual({ x: 10, y: 20, w: 100, h: 50 });
    expect(root.querySelector(".region")).toBeNull();
  });
  it("normalises a drag towards the top left", async () => {
    const p = selectRegion(root);
    mouse(overlay(), "mousedown", 110, 70);
    mouse(overlay(), "mouseup", 10, 20);
    expect(await p).toEqual({ x: 10, y: 20, w: 100, h: 50 });
  });
  it("Esc cancels", async () => {
    const p = selectRegion(root);
    mouse(overlay(), "mousedown", 10, 20);
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, composed: true }));
    expect(await p).toBeNull();
    expect(root.querySelector(".region")).toBeNull();
  });
  it("a tiny drag counts as cancel", async () => {
    const p = selectRegion(root);
    mouse(overlay(), "mousedown", 10, 10);
    mouse(overlay(), "mouseup", 13, 13);
    expect(await p).toBeNull();
  });
});
