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
    expect(toasts()).toEqual([{ type: "glance:toast", kind: "saved", text: "toast_saved|Refs / cats|b.png", thumb: "https://a/b.png" }]);
    expect(h.sent[0].tabId).toBe(4);
  });

  it("exists: shows the already-in toast", async () => {
    collect.mockResolvedValue({ ok: true, status: "exists", name: "b.png", place: "收集箱" });
    await collectOne(item(), { id: 4 }, deps);
    expect(toasts()).toEqual([{ type: "glance:toast", kind: "exists", text: "toast_exists|收集箱|b.png", thumb: "https://a/b.png" }]);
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

  it("single collect toast carries reveal token and thumb", async () => {
    collect.mockResolvedValue({ ok: true, status: "saved", name: "b.png", place: "p", reveal: "ab" });
    await collectOne(item(), { id: 4 }, deps);
    expect(toasts()[0]).toMatchObject({ kind: "saved", reveal: "ab", thumb: "https://a/b.png" });
  });

  it("thumb omitted for blob: and other unsafe src", async () => {
    collect.mockResolvedValue({ ok: true, status: "saved", name: "b.png", place: "p", reveal: "ab" });
    for (const src of ["blob:https://a/x", "javascript:alert(1)", "data:text/html,hi", "file:///x.png"]) {
      h.sent.length = 0;
      await collectOne(item({ src }), { id: 4 }, deps);
      expect(toasts()[0]).not.toHaveProperty("thumb");
      expect(toasts()[0]).toMatchObject({ reveal: "ab" });
    }
    h.sent.length = 0;
    await collectOne(item({ src: "DATA:image/png;base64,AA" }), { id: 4 }, deps);
    expect(toasts()[0].thumb).toBe("DATA:image/png;base64,AA");
  });

  it("silent mode sends no toast", async () => {
    collect.mockResolvedValue({ ok: true, status: "saved", name: "b.png", place: "x" });
    await collectOne(item(), { id: 1 }, deps, { silent: true });
    expect(h.sent.length).toBe(0);
  });
});

describe("collectBatch", () => {
  const batch = (n: number, extra = {}) => ({
    type: "glance:collect" as const,
    items: Array.from({ length: n }, (_, i) => ({ src: `https://a/${i}.png` })),
    target,
    group: "g1",
    pageUrl: "https://a",
    title: "T",
    ...extra,
  });

  it("sends progress toasts to the top frame, a summary, one group and the batch tags", async () => {
    const { collectBatch } = await import("./collect");
    (globalThis as any).fetch = vi.fn(async () => new Response(new Uint8Array([1, 2]), { headers: { "content-length": "2" } }));
    collect
      .mockResolvedValueOnce({ ok: true, status: "saved", name: "0.png", place: "p" })
      .mockResolvedValueOnce({ ok: true, status: "exists", name: "1.png", place: "p" })
      .mockResolvedValueOnce({ ok: false, code: "writeFailed" });
    h.store.tags = ["stored"];
    const r = await collectBatch(batch(3, { tags: ["x"] }) as any, { id: 7, frameId: 2 }, deps);
    expect(r).toEqual({ saved: 1, exists: 1, failed: 1 });
    const texts = toasts().map((t) => t.text);
    expect(texts).toEqual([
      "progress_collecting|1|3",
      "progress_collecting|2|3",
      "progress_collecting|3|3",
      "summary_done|1summary_exists|1summary_failed|1",
    ]);
    expect(toasts().slice(0, 3).every((t) => t.kind === "progress")).toBe(true);
    expect(h.sent.every((s) => s.tabId === 7 && s.opts?.frameId === 0)).toBe(true);
    for (const c of collect.mock.calls) expect(c[0]).toMatchObject({ group: "g1", tags: ["x"] });
  });

  it("batch summary has no reveal", async () => {
    const { collectBatch } = await import("./collect");
    (globalThis as any).fetch = vi.fn(async () => new Response(new Uint8Array([1]), { headers: { "content-length": "1" } }));
    collect.mockResolvedValue({ ok: true, status: "saved", name: "a", place: "p", reveal: "ab" });
    await collectBatch(batch(2) as any, { id: 7 }, deps);
    for (const t of toasts()) {
      expect(t).not.toHaveProperty("reveal");
      expect(t).not.toHaveProperty("thumb");
    }
  });

  it("a single image shows no progress or summary", async () => {
    const { collectBatch } = await import("./collect");
    collect.mockResolvedValue({ ok: true, status: "saved", name: "0.png", place: "p" });
    await collectBatch(batch(1) as any, { id: 7 }, deps);
    expect(toasts().map((t) => t.kind)).toEqual(["saved"]);
  });

  it("all failed: the summary is an error toast", async () => {
    const { collectBatch } = await import("./collect");
    (globalThis as any).fetch = vi.fn(async () => new Response(new Uint8Array([1]), { headers: { "content-length": "1" } }));
    collect.mockResolvedValue({ ok: false, code: "writeFailed" });
    await collectBatch(batch(2) as any, { id: 7 }, deps);
    const last = toasts().at(-1)!;
    expect(last.kind).toBe("error");
    expect(last.text).toBe("summary_done|0summary_failed|2");
  });

  it("sanitizes the batch tags", async () => {
    const { collectBatch } = await import("./collect");
    (globalThis as any).fetch = vi.fn(async () => new Response(new Uint8Array([1]), { headers: { "content-length": "1" } }));
    collect.mockResolvedValue({ ok: true, status: "saved", name: "a", place: "p" });
    await collectBatch(batch(1, { tags: [" a ", "a", "", "y".repeat(80)] }) as any, { id: 7 }, deps);
    const tags = collect.mock.calls[0][0].tags as string[];
    expect(tags[0]).toBe("a");
    expect(tags).toHaveLength(2);
    expect(tags[1]).toHaveLength(64);
  });
});
