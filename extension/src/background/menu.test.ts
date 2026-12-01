import { describe, expect, it } from "vitest";
import type { Hello } from "../shared/proto";
import { applyMenu, buildMenu } from "./menu";

const msg = (k: string, s?: string) => (s ? `${k}:${s}` : k);
const hello = (libs: Hello["libs"]): Hello => ({ v: 1, min: 1, app: "1", libs, inbox: "Inbox" });
const lib = { uid: "u1", name: "Refs", offline: false };

describe("buildMenu", () => {
  it("version failure: extension-needs-update item; old host: host-old item", () => {
    expect(buildMenu(null, [], msg, "version")[1].title).toBe("menu_extOld");
    expect(buildMenu(null, [], msg, "disconnected")[1].title).toBe("menu_noHost");
    expect(buildMenu({ ...hello([lib]), v: 0 }, [], msg)[1].title).toBe("menu_hostOld");
  });
  it("not connected: one info child", () => {
    const m = buildMenu(null, [], msg);
    expect(m.map((i) => [i.id, i.title, i.parentId])).toEqual([
      ["glance", "menu_root", undefined],
      ["glance:info", "menu_noHost", "glance"],
    ]);
    expect(m[0].contexts).toEqual(["image"]);
  });

  it("no library: one info child", () => {
    const m = buildMenu(hello([]), [], msg);
    expect(m.map((i) => i.title)).toEqual(["menu_root", "menu_noLibrary"]);
  });

  it("inbox, recent (labelled by targetLabel), separator, pick", () => {
    const recent = [
      { lib: "u1", rel: "cats" },
      { lib: "u1", rel: "" },
      { lib: "gone", rel: "x" },
    ];
    const m = buildMenu(hello([lib]), recent, msg);
    expect(m.map((i) => i.id)).toEqual([
      "glance",
      "glance:inbox",
      "glance:recent:0",
      "glance:recent:1",
      "glance:sep",
      "glance:pick",
    ]);
    expect(m[1].title).toBe("menu_default:Inbox");
    expect(m[2].title).toBe("Refs / cats");
    expect(m[3].title).toBe("Refs");
    expect(m[4].type).toBe("separator");
    expect(m[5].title).toBe("menu_pick");
  });

  it("at most 3 recent", () => {
    const recent = [0, 1, 2, 3].map((i) => ({ lib: "u1", rel: `d${i}` }));
    const m = buildMenu(hello([lib]), recent, msg);
    expect(m.filter((i) => i.id.startsWith("glance:recent:")).length).toBe(3);
  });
});

describe("applyMenu", () => {
  it("serializes concurrent calls: one set of items remains", async () => {
    const live = new Map<string, any>();
    (globalThis as any).chrome = {
      runtime: { lastError: undefined },
      contextMenus: {
        removeAll: async () => {
          await new Promise((r) => setTimeout(r, 5));
          live.clear();
        },
        create: (p: any, cb?: () => void) => {
          if (live.has(p.id)) (globalThis as any).chrome.runtime.lastError = { message: "dup" };
          live.set(p.id, p);
          cb?.();
        },
      },
    };
    const items = buildMenu(null, [], msg);
    await Promise.all([applyMenu(items), applyMenu(items)]);
    expect(live.size).toBe(2);
    expect((globalThis as any).chrome.runtime.lastError).toBeUndefined();
  });
});
