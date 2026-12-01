// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Hello } from "../shared/proto";
import { openPicker } from "./picker";

const hello: Hello = { v: 1, min: 1, app: "1", inbox: "Inbox", libs: [{ uid: "u1", name: "Refs", offline: false }] };
let root: ShadowRoot;
const flush = () => new Promise((r) => setTimeout(r, 0));
const click = (sel: string) => (root.querySelector(sel) as HTMLElement).click();

beforeEach(() => {
  (globalThis as any).chrome = { i18n: { getMessage: (k: string) => k } };
  root = document.createElement("div").attachShadow({ mode: "open" });
});

describe("openPicker", () => {
  it("enter a subfolder then collect here", async () => {
    const listDirs = vi.fn(async (_l: string, rel: string) => (rel === "" ? ["角色", "场景"] : []));
    const p = openPicker(root, hello, listDirs);
    click("[data-lib=u1]");
    await flush();
    expect(listDirs).toHaveBeenCalledWith("u1", "");
    click("[data-dir=角色]");
    await flush();
    expect(listDirs).toHaveBeenLastCalledWith("u1", "角色");
    click("[data-action=confirm]");
    expect(await p).toEqual({ lib: "u1", rel: "角色" });
    expect(root.querySelector(".backdrop")).toBeNull();
  });

  it("Esc resolves null", async () => {
    const p = openPicker(root, hello, async () => []);
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    expect(await p).toBeNull();
    expect(root.querySelector(".backdrop")).toBeNull();
  });

  it("click outside resolves null", async () => {
    const p = openPicker(root, hello, async () => []);
    root.querySelector(".backdrop")!.dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
    expect(await p).toBeNull();
  });

  it("two levels and Back", async () => {
    const listDirs = vi.fn(async (_l: string, rel: string) => (rel === "" ? ["角色"] : rel === "角色" ? ["子"] : []));
    const p = openPicker(root, hello, listDirs);
    click("[data-lib=u1]");
    await flush();
    click("[data-dir=角色]");
    await flush();
    click("[data-dir=子]");
    await flush();
    click("[data-action=back]");
    await flush();
    click("[data-dir=子]");
    await flush();
    click("[data-action=confirm]");
    expect(await p).toEqual({ lib: "u1", rel: "角色/子" });
  });

  it("opening a second picker closes the first", async () => {
    const p1 = openPicker(root, hello, async () => []);
    const p2 = openPicker(root, hello, async () => []);
    expect(await p1).toBeNull();
    expect(root.querySelectorAll(".backdrop")).toHaveLength(1);
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    expect(await p2).toBeNull();
  });
});
