// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Hello, TreeList } from "../shared/proto";
import type { Target } from "../shared/targets";
import { installDropPanel, type PanelDeps } from "./dropPanel";

const hello = (over: Partial<Hello> = {}): Hello => ({
  v: 2,
  min: 1,
  app: "1.3.0",
  libs: [
    { uid: "u1", name: "海外棋牌", offline: false },
    { uid: "u2", name: "美区项目", offline: false },
  ],
  default: "u1",
  inbox: "海外棋牌/收集箱",
  ...over,
});

const trees: Record<string, TreeList> = {
  u1: {
    truncated: false,
    dirs: [
      { rel: "a", name: "a", depth: 0 },
      { rel: "a/x", name: "x", depth: 1 },
      { rel: "a/x/y", name: "y", depth: 2 },
      { rel: "b", name: "b", depth: 0 },
    ],
  },
  u2: { truncated: false, dirs: [{ rel: "z", name: "z", depth: 0 }] },
};

let root: ShadowRoot;
let onDrop: ReturnType<typeof vi.fn>;
let off: () => void;
let deps: PanelDeps;
let h: Hello | null;
let recent: Target[];
let treeFn: ReturnType<typeof vi.fn<(lib: string) => Promise<TreeList | null>>>;
let pickFn: ReturnType<typeof vi.fn<(h: Hello, lib: string) => Promise<Target | null>>>;
let enabled: boolean;
let legacy: ReturnType<typeof vi.fn<() => (() => void) & { show(src: string): void }>>;
let legacyShow: ReturnType<typeof vi.fn<(s: string) => void>>;
let legacyOff: ReturnType<typeof vi.fn<() => void>>;

const q = (s: string) => root.querySelector(s) as HTMLElement | null;
const qa = (s: string) => Array.from(root.querySelectorAll(s)) as HTMLElement[];
const ev = (type: string, init: Record<string, unknown> = {}) => {
  const e = new Event(type, { bubbles: true, cancelable: true }) as any;
  Object.assign(e, init);
  return e as Event;
};
const settle = () => vi.advanceTimersByTimeAsync(0);
async function startDrag() {
  document.getElementById("i")!.dispatchEvent(ev("dragstart"));
  await settle();
  await settle();
}
function install() {
  off = installDropPanel(document, root, deps, onDrop as any, { allowUntrusted: true, legacy });
}

beforeEach(() => {
  vi.useFakeTimers();
  (globalThis as any).chrome = { i18n: { getMessage: (k: string, s?: string) => (s ? `${k}:${s}` : k) } };
  document.body.innerHTML = '<img id="i" src="https://x.test/a.png"><p id="p">text</p>';
  root = document.createElement("div").attachShadow({ mode: "open" });
  onDrop = vi.fn();
  h = hello();
  recent = [];
  enabled = true;
  legacyShow = vi.fn<(s: string) => void>();
  legacyOff = vi.fn<() => void>();
  legacy = vi.fn(() => Object.assign(() => legacyOff(), { show: (src: string) => legacyShow(src) }));
  treeFn = vi.fn<(lib: string) => Promise<TreeList | null>>(async (lib: string) => trees[lib] ?? null);
  pickFn = vi.fn<(h: Hello, lib: string) => Promise<Target | null>>(async () => null);
  deps = {
    state: async () => ({ hello: h, recent }),
    tree: (lib) => treeFn(lib),
    label: (t) => (t.lib === null ? "INBOX" : `L:${t.lib}/${t.rel}`),
    pick: (hl, lib) => pickFn(hl, lib),
    enabled: async () => enabled,
  };
  install();
});
afterEach(() => {
  off?.();
  vi.useRealTimers();
});

describe("installDropPanel", () => {
  it("drops on inbox collect to default inbox", async () => {
    await startDrag();
    expect(q("[data-inbox]")!.textContent).toContain("panel_inbox:INBOX");
    const e = ev("drop");
    q("[data-inbox]")!.dispatchEvent(e);
    expect(e.defaultPrevented).toBe(true);
    expect(onDrop).toHaveBeenCalledWith("https://x.test/a.png", { lib: null, rel: "" });
    expect(q(".drop-panel")).toBeNull();
  });

  it("drops on a tree row collect there", async () => {
    await startDrag();
    q('[data-rel="a"]')!.dispatchEvent(ev("drop"));
    expect(onDrop).toHaveBeenCalledWith("https://x.test/a.png", { lib: "u1", rel: "a" });
  });

  it("drops on a recent entry", async () => {
    recent = [{ lib: "u2", rel: "z" }];
    await startDrag();
    expect(q("[data-recent='0']")!.textContent).toBe("L:u2/z");
    q("[data-recent='0']")!.dispatchEvent(ev("drop"));
    expect(onDrop).toHaveBeenCalledWith("https://x.test/a.png", { lib: "u2", rel: "z" });
  });

  it("opens on the library of the latest recent target", async () => {
    recent = [{ lib: "u2", rel: "z" }];
    await startDrag();
    expect(treeFn).toHaveBeenCalledWith("u2");
    expect(q('[data-lib="u2"]')!.getAttribute("aria-selected")).toBe("true");
  });

  it("lib tabs hidden with one library", async () => {
    h = hello({ libs: [{ uid: "u1", name: "海外棋牌", offline: false }, { uid: "u2", name: "离线", offline: true }] });
    await startDrag();
    expect(q(".drop-panel")).not.toBeNull();
    expect(qa("[data-lib]")).toHaveLength(0);
  });

  it("hover 500ms on tab switches library", async () => {
    await startDrag();
    expect(qa("[data-rel]").map((r) => r.dataset.rel)).toEqual(["a", "a/x", "b"]);
    const tab = q('[data-lib="u2"]')!;
    tab.dispatchEvent(ev("dragover"));
    await vi.advanceTimersByTimeAsync(499);
    expect(treeFn).not.toHaveBeenCalledWith("u2");
    await vi.advanceTimersByTimeAsync(2);
    expect(treeFn).toHaveBeenCalledWith("u2");
    expect(qa("[data-rel]").map((r) => r.dataset.rel)).toEqual(["z"]);
    q('[data-rel="z"]')!.dispatchEvent(ev("drop"));
    expect(onDrop).toHaveBeenCalledWith("https://x.test/a.png", { lib: "u2", rel: "z" });
  });

  it("leaving the tab cancels the switch", async () => {
    await startDrag();
    const tab = q('[data-lib="u2"]')!;
    tab.dispatchEvent(ev("dragover"));
    await vi.advanceTimersByTimeAsync(300);
    tab.dispatchEvent(ev("dragleave", { relatedTarget: null }));
    await vi.advanceTimersByTimeAsync(500);
    expect(treeFn).not.toHaveBeenCalledWith("u2");
  });

  it("hover 600ms expands collapsed folder", async () => {
    treeFn.mockImplementation(async () => ({
      truncated: false,
      dirs: [
        { rel: "a", name: "a", depth: 0 },
        { rel: "a/x", name: "x", depth: 1 },
        { rel: "a/x/y", name: "y", depth: 2 },
      ],
    }));
    await startDrag();
    expect(q('[data-rel="a/x/y"]')).toBeNull();
    q('[data-rel="a/x"]')!.dispatchEvent(ev("dragover"));
    await vi.advanceTimersByTimeAsync(599);
    expect(q('[data-rel="a/x/y"]')).toBeNull();
    await vi.advanceTimersByTimeAsync(2);
    expect(q('[data-rel="a/x/y"]')).not.toBeNull();
    expect(q('[data-rel="a/x/y"]')!.style.paddingLeft).toBe("32px");
  });

  it("edge autoscroll", async () => {
    await startDrag();
    const list = q("[data-list]")!;
    list.getBoundingClientRect = () => ({ top: 100, bottom: 200, left: 0, right: 100, width: 100, height: 100, x: 0, y: 100, toJSON() {} }) as DOMRect;
    let top = 50;
    Object.defineProperty(list, "scrollTop", { get: () => top, set: (v) => (top = v), configurable: true });
    list.dispatchEvent(ev("dragover", { clientY: 190 }));
    await vi.advanceTimersByTimeAsync(40);
    expect(top).toBeGreaterThan(50);
    const t1 = top;
    list.dispatchEvent(ev("dragover", { clientY: 150 }));
    await vi.advanceTimersByTimeAsync(100);
    expect(top).toBe(t1);
    list.dispatchEvent(ev("dragover", { clientY: 105 }));
    await vi.advanceTimersByTimeAsync(40);
    expect(top).toBeLessThan(t1);
  });

  it("drop on more opens picker then collects", async () => {
    pickFn.mockResolvedValue({ lib: "u1", rel: "new/dir" });
    await startDrag();
    q("[data-more]")!.dispatchEvent(ev("drop"));
    expect(q(".drop-panel")).toBeNull();
    await settle();
    expect(pickFn).toHaveBeenCalledWith(h, "u1");
    expect(onDrop).toHaveBeenCalledWith("https://x.test/a.png", { lib: "u1", rel: "new/dir" });
  });

  it("picker cancelled collects nothing", async () => {
    await startDrag();
    q("[data-more]")!.dispatchEvent(ev("drop"));
    await settle();
    expect(pickFn).toHaveBeenCalled();
    expect(onDrop).not.toHaveBeenCalled();
  });

  it("no default library disables inbox", async () => {
    // 主机没有默认库时线上格式是 `"default": null`。
    h = hello({ default: null });
    await startDrag();
    const inbox = q("[data-inbox]")!;
    expect(inbox.getAttribute("aria-disabled")).toBe("true");
    expect(inbox.textContent).toBe("panel_noDefault");
    inbox.dispatchEvent(ev("drop"));
    expect(onDrop).not.toHaveBeenCalled();
  });

  it("missing default field also disables inbox", async () => {
    h = hello();
    delete h.default;
    await startDrag();
    expect(q("[data-inbox]")!.getAttribute("aria-disabled")).toBe("true");
  });

  it("truncated tree shows note", async () => {
    treeFn.mockImplementation(async () => ({ truncated: true, dirs: [{ rel: "a", name: "a", depth: 0 }] }));
    await startDrag();
    expect(q("[data-truncated]")!.textContent).toBe("panel_truncated");
  });

  it("tree failure still shows inbox and recent", async () => {
    recent = [{ lib: "u1", rel: "a" }];
    treeFn.mockImplementation(async () => {
      throw new Error("x");
    });
    await startDrag();
    expect(q("[data-inbox]")).not.toBeNull();
    expect(q("[data-recent='0']")).not.toBeNull();
    expect(qa("[data-rel]")).toHaveLength(0);
    treeFn.mockImplementation(() => undefined as any);
    q('[data-lib="u2"]')!.dispatchEvent(ev("dragover"));
    await vi.advanceTimersByTimeAsync(501);
    expect(q("[data-inbox]")).not.toBeNull();
    expect(qa("[data-rel]")).toHaveLength(0);
  });

  it("drop outside the panel is not intercepted", async () => {
    await startDrag();
    const e = ev("drop");
    document.getElementById("p")!.dispatchEvent(e);
    expect(e.defaultPrevented).toBe(false);
    expect(q(".drop-panel")).toBeNull();
    expect(onDrop).not.toHaveBeenCalled();
  });

  it("protocol 1 host falls back to legacy", async () => {
    h = hello({ v: 1 });
    await startDrag();
    expect(legacy).toHaveBeenCalledTimes(1);
    expect(legacyShow).toHaveBeenCalledWith("https://x.test/a.png"); // 第一次拖动就显示
    expect(q(".drop-panel")).toBeNull();
    await startDrag();
    expect(legacy).toHaveBeenCalledTimes(1);
    expect(legacyShow).toHaveBeenCalledTimes(2);
  });

  it("legacy zone does not show once the setting is turned off", async () => {
    h = hello({ v: 1 });
    await startDrag();
    expect(legacyShow).toHaveBeenCalledTimes(1);
    enabled = false;
    await startDrag();
    expect(legacyShow).toHaveBeenCalledTimes(1);
  });

  it("upgrading to protocol 2 stops the legacy zone", async () => {
    h = hello({ v: 1 });
    await startDrag();
    h = hello({ v: 2 });
    await startDrag();
    expect(legacyOff).toHaveBeenCalledTimes(1);
    expect(q(".drop-panel")).not.toBeNull();
  });

  it("disabled setting shows nothing", async () => {
    enabled = false;
    await startDrag();
    expect(q(".drop-panel")).toBeNull();
    expect(legacy).not.toHaveBeenCalled();
  });

  it("no host shows nothing", async () => {
    h = null;
    await startDrag();
    expect(q(".drop-panel")).toBeNull();
  });

  it("dragend / Esc hide without collecting", async () => {
    await startDrag();
    document.getElementById("i")!.dispatchEvent(ev("dragend"));
    expect(q(".drop-panel")).toBeNull();
    await startDrag();
    expect(q(".drop-panel")).not.toBeNull();
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    expect(q(".drop-panel")).toBeNull();
    expect(onDrop).not.toHaveBeenCalled();
  });

  it("dragend before state arrives: never shows", async () => {
    const img = document.getElementById("i")!;
    img.dispatchEvent(ev("dragstart"));
    img.dispatchEvent(ev("dragend"));
    await settle();
    await settle();
    expect(q(".drop-panel")).toBeNull();
  });

  it("pointer leaving the window hides it", async () => {
    await startDrag();
    document.dispatchEvent(ev("dragleave", { clientX: 0, clientY: 50, relatedTarget: null }));
    expect(q(".drop-panel")).toBeNull();
  });

  it("uninstall clears panel and timers", async () => {
    await startDrag();
    q('[data-lib="u2"]')!.dispatchEvent(ev("dragover"));
    off();
    await vi.advanceTimersByTimeAsync(1000);
    expect(q(".drop-panel")).toBeNull();
    expect(treeFn).not.toHaveBeenCalledWith("u2");
    expect(vi.getTimerCount()).toBe(0);
  });
});
