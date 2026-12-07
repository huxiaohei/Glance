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

  it("new folder returns rel with the new name", async () => {
    const listDirs = vi.fn(async (_l: string, rel: string) => (rel === "" ? ["a"] : []));
    const p = openPicker(root, hello, listDirs);
    click("[data-lib=u1]");
    await flush();
    click("[data-dir=a]");
    await flush();
    click("[data-action=newDir]");
    const input = root.querySelector("input") as HTMLInputElement;
    input.value = "谷歌商店";
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    expect(await p).toEqual({ lib: "u1", rel: "a/谷歌商店" });
  });

  it("invalid name is refused", async () => {
    let resolved = false;
    const p = openPicker(root, hello, async () => []);
    void p.then(() => (resolved = true));
    click("[data-lib=u1]");
    await flush();
    click("[data-action=newDir]");
    const input = root.querySelector("input") as HTMLInputElement;
    input.value = "CON";
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await flush();
    expect(resolved).toBe(false);
    expect(input.getAttribute("aria-invalid")).toBe("true");
    expect(root.textContent).toContain("picker_badName");
  });

  it("opts.lib opens that library directly", async () => {
    const listDirs = vi.fn(async () => ["x"]);
    const p = openPicker(root, hello, listDirs, { lib: "u1" });
    await flush();
    expect(listDirs).toHaveBeenCalledWith("u1", "");
    expect(root.querySelector("[data-dir=x]")).not.toBeNull();
    click("[data-action=confirm]");
    expect(await p).toEqual({ lib: "u1", rel: "" });
  });

  it("Esc closes the input first", async () => {
    let resolved = false;
    const p = openPicker(root, hello, async () => [], { lib: "u1" });
    void p.then(() => (resolved = true));
    await flush();
    click("[data-action=newDir]");
    const esc = () => document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    esc();
    await flush();
    expect(root.querySelector("input")).toBeNull();
    expect(resolved).toBe(false);
    esc();
    expect(await p).toBeNull();
  });

  it("keyup and keypress in the input do not leak to the page", async () => {
    document.body.append(root.host);
    const seen: string[] = [];
    const on = (e: Event) => seen.push(e.type);
    document.addEventListener("keyup", on);
    document.addEventListener("keypress", on);
    document.addEventListener("keydown", on);
    const p = openPicker(root, hello, async () => [], { lib: "u1" });
    await flush();
    click("[data-action=newDir]");
    const input = root.querySelector("input") as HTMLInputElement;
    for (const t of ["keyup", "keypress", "keydown"]) input.dispatchEvent(new KeyboardEvent(t, { key: "a", bubbles: true, composed: true }));
    document.removeEventListener("keyup", on);
    document.removeEventListener("keypress", on);
    document.removeEventListener("keydown", on);
    expect(seen).toEqual([]);
    click("[data-action=cancel]");
    await p;
  });

  it("Enter during IME composition (keyCode 229) does not submit", async () => {
    const p = openPicker(root, hello, async () => [], { lib: "u1" });
    await flush();
    click("[data-action=newDir]");
    const input = root.querySelector("input") as HTMLInputElement;
    input.value = "ok";
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", keyCode: 229, bubbles: true }));
    expect(root.querySelector(".backdrop")).not.toBeNull();
    expect(input.hasAttribute("aria-invalid")).toBe(false);
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    expect(await p).toEqual({ lib: "u1", rel: "ok" });
  });

  it("opts.lib pointing at an offline library shows the library list", async () => {
    const h: Hello = { ...hello, libs: [{ uid: "u1", name: "Refs", offline: true }] };
    const listDirs = vi.fn(async () => []);
    const p = openPicker(root, h, listDirs, { lib: "u1" });
    await flush();
    expect(listDirs).not.toHaveBeenCalled();
    expect(root.querySelector("[data-lib=u1]")).not.toBeNull();
    click("[data-lib=u1]");
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    await p;
  });

  it("an existing folder name returns that rel", async () => {
    const p = openPicker(root, hello, async (_l, rel) => (rel === "" ? ["a"] : []), { lib: "u1" });
    await flush();
    click("[data-action=newDir]");
    const input = root.querySelector("input") as HTMLInputElement;
    input.value = "a";
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    expect(await p).toEqual({ lib: "u1", rel: "a" });
  });

  it("typing clears aria-invalid", async () => {
    const p = openPicker(root, hello, async () => [], { lib: "u1" });
    await flush();
    click("[data-action=newDir]");
    const input = root.querySelector("input") as HTMLInputElement;
    input.value = "CON";
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    expect(input.getAttribute("aria-invalid")).toBe("true");
    input.dispatchEvent(new Event("input", { bubbles: true }));
    expect(input.hasAttribute("aria-invalid")).toBe(false);
    click("[data-action=cancel]");
    await p;
  });

  it("Esc with focus inside the input closes only the input row", async () => {
    let resolved = false;
    const p = openPicker(root, hello, async () => [], { lib: "u1" });
    void p.then(() => (resolved = true));
    await flush();
    click("[data-action=newDir]");
    const input = root.querySelector("input") as HTMLInputElement;
    document.body.append(root.host);
    input.focus();
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, composed: true }));
    await flush();
    expect(root.querySelector("input")).toBeNull();
    expect(resolved).toBe(false);
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    expect(await p).toBeNull();
  });
});
