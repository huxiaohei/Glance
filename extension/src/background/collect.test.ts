import { beforeEach, describe, expect, it, vi } from "vitest";
import { collectOne, type Deps } from "./collect";
import { stubChrome } from "./chromeStub";
import { getState } from "./state";

let h: ReturnType<typeof stubChrome>;
const collect = vi.fn();
const rebuildMenu = vi.fn(async () => {});
const deps: Deps = {
  client: async () => ({ collect }) as any,
  rebuildMenu,
  msg: (k, s) => [k, ...[s ?? []].flat()].join("|"),
};
const target = { lib: "u1", rel: "cats" };
const item = (extra = {}) => ({
  src: "https://a/b.png",
  pageUrl: "https://a",
  title: "T",
  target,
  group: "g",
  bytes: new Uint8Array([1, 2, 3]),
  ...extra,
});
const toasts = () => h.sent.map((s) => s.msg);

beforeEach(() => {
  h = stubChrome();
  collect.mockReset();
  rebuildMenu.mockClear();
});

describe("collectOne", () => {
  it("saved: updates recent, sends tags, shows saved toast", async () => {
    h.store.tags = ["a", "b"];
    collect.mockResolvedValue({ ok: true, status: "saved", name: "b.png", place: "Refs / cats" });
    const r = await collectOne(item(), { id: 4 }, deps);
    expect(r).toMatchObject({ ok: true, status: "saved" });
    const [meta, bytes] = collect.mock.calls[0];
    expect(meta).toMatchObject({ lib: "u1", rel: "cats", imageUrl: "https://a/b.png", tags: ["a", "b"], group: "g" });
    expect([...bytes]).toEqual([1, 2, 3]);
    expect((await getState()).recent).toEqual([target]);
    expect(rebuildMenu).toHaveBeenCalled();
    expect(toasts()).toEqual([{ type: "glance:toast", kind: "saved", text: "toast_saved|Refs / cats|b.png" }]);
    expect(h.sent[0].tabId).toBe(4);
  });

  it("exists: shows the already-in toast", async () => {
    collect.mockResolvedValue({ ok: true, status: "exists", name: "b.png", place: "收集箱" });
    await collectOne(item(), { id: 4 }, deps);
    expect(toasts()).toEqual([{ type: "glance:toast", kind: "exists", text: "toast_exists|收集箱|b.png" }]);
  });

  it("badTarget: drops the target from recent and rebuilds the menu", async () => {
    h.store.recent = [target, { lib: "u1", rel: "dogs" }];
    collect.mockResolvedValue({ ok: false, code: "badTarget" });
    const r = await collectOne(item(), { id: 4 }, deps);
    expect(r).toEqual({ ok: false, code: "badTarget" });
    expect((await getState()).recent).toEqual([{ lib: "u1", rel: "dogs" }]);
    expect(rebuildMenu).toHaveBeenCalled();
    expect(toasts()[0]).toMatchObject({ kind: "error", text: "err_badTarget" });
  });

  it("data: and screenshot sources send an empty imageUrl", async () => {
    collect.mockResolvedValue({ ok: true, status: "saved", name: "s.png", place: "x" });
    await collectOne(item({ src: "data:image/png;base64,AAAA" }), { id: 1 }, deps);
    expect(collect.mock.calls[0][0].imageUrl).toBe("");
  });

  it("fetch failure shows an error toast and never contacts the host", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => new Response("", { status: 403 })));
    h.pageReply.current = () => ({ ok: false });
    const r = await collectOne(item({ bytes: undefined }), { id: 1 }, deps);
    expect(r).toEqual({ ok: false, code: "fetchFailed" });
    expect(collect).not.toHaveBeenCalled();
    expect(toasts().at(-1)).toMatchObject({ kind: "error", text: "err_fetchFailed" });
    vi.unstubAllGlobals();
  });

  it("silent mode sends no toast", async () => {
    collect.mockResolvedValue({ ok: true, status: "saved", name: "b.png", place: "x" });
    await collectOne(item(), { id: 1 }, deps, { silent: true });
    expect(h.sent.length).toBe(0);
  });
});
