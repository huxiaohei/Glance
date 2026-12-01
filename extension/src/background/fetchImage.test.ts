import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fetchImage } from "./fetchImage";
import { stubChrome } from "./chromeStub";

let h: ReturnType<typeof stubChrome>;
beforeEach(() => {
  h = stubChrome();
});
afterEach(() => vi.unstubAllGlobals());

const b64 = (a: number[]) => Buffer.from(a).toString("base64");

describe("fetchImage", () => {
  it("decodes data: urls without network", async () => {
    const f = vi.fn();
    vi.stubGlobal("fetch", f);
    const out = await fetchImage(`data:image/png;base64,${b64([1, 2, 3, 250])}`, 1, 0);
    expect([...out]).toEqual([1, 2, 3, 250]);
    expect([...(await fetchImage("data:text/plain,a%20b", 1, 0))]).toEqual([97, 32, 98]);
    expect(f).not.toHaveBeenCalled();
  });

  it("uses background fetch with credentials", async () => {
    const f = vi.fn(async () => new Response(new Uint8Array([9, 8, 7])));
    vi.stubGlobal("fetch", f);
    const out = await fetchImage("https://a/b.png", 1, 0);
    expect([...out]).toEqual([9, 8, 7]);
    expect(f).toHaveBeenCalledWith("https://a/b.png", { credentials: "include" });
    expect(h.sent.length).toBe(0);
  });

  it("403 falls back to the page script", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => new Response("no", { status: 403 })));
    h.pageReply.current = () => ({ ok: true, data: b64([5, 6]) });
    const out = await fetchImage("https://a/b.png", 7, 3);
    expect([...out]).toEqual([5, 6]);
    expect(h.sent[0]).toEqual({
      tabId: 7,
      msg: { type: "glance:fetch", url: "https://a/b.png" },
      opts: { frameId: 3 },
    });
  });

  it("network error also falls back; blob: goes straight to the page", async () => {
    const f = vi.fn(async () => {
      throw new TypeError("net");
    });
    vi.stubGlobal("fetch", f);
    h.pageReply.current = () => ({ ok: true, data: b64([1]) });
    expect([...(await fetchImage("https://a/b.png", 1, 0))]).toEqual([1]);
    f.mockClear();
    expect([...(await fetchImage("blob:https://a/xyz", 1, 0))]).toEqual([1]);
    expect(f).not.toHaveBeenCalled();
  });

  it("both fail -> fetchFailed", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => new Response("", { status: 500 })));
    h.pageReply.current = () => ({ ok: false });
    await expect(fetchImage("https://a/b.png", 1, 0)).rejects.toMatchObject({ code: "fetchFailed" });
    (globalThis as any).chrome.tabs.sendMessage = async () => {
      throw new Error("no receiver");
    };
    await expect(fetchImage("blob:x", 1, 0)).rejects.toMatchObject({ code: "fetchFailed" });
  });

  it("over the cap -> tooLarge (declared length, page data)", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => new Response("x", { headers: { "content-length": "11" } })),
    );
    await expect(fetchImage("https://a/b.png", 1, 0, 10)).rejects.toMatchObject({ code: "tooLarge" });
    h.pageReply.current = () => ({ ok: true, data: b64(new Array(100).fill(1)) });
    await expect(fetchImage("blob:x", 1, 0, 10)).rejects.toMatchObject({ code: "tooLarge" });
  });

  it("no Content-Length: stops reading and cancels the stream once over the cap", async () => {
    let pulled = 0;
    let cancelled = false;
    const stream = new ReadableStream<Uint8Array>({
      pull(c) {
        pulled++;
        c.enqueue(new Uint8Array(4));
      },
      cancel() {
        cancelled = true;
      },
    });
    vi.stubGlobal("fetch", vi.fn(async () => new Response(stream)));
    await expect(fetchImage("https://a/b.png", 1, 0, 10)).rejects.toMatchObject({ code: "tooLarge" });
    expect(cancelled).toBe(true);
    expect(pulled).toBeLessThan(10);
  });

  it("streamed body within the cap is concatenated", async () => {
    vi.stubGlobal("fetch", vi.fn(async () => new Response(new Uint8Array([1, 2, 3, 4, 5]))));
    expect([...(await fetchImage("https://a/b.png", 1, 0, 10))]).toEqual([1, 2, 3, 4, 5]);
  });
});
