import { afterEach, describe, expect, it, vi } from "vitest";
import { HostClient, IDLE_MS, IMAGE_MS, type Port } from "./client";
import { CHUNK, hasPanel, type Hello } from "./proto";

class FakePort implements Port {
  sent: any[] = [];
  private msgs: ((m: any) => void)[] = [];
  private discs: (() => void)[] = [];
  onMessage = { addListener: (f: (m: any) => void) => void this.msgs.push(f) };
  onDisconnect = { addListener: (f: () => void) => void this.discs.push(f) };
  postMessage(m: any) {
    this.sent.push(m);
  }
  disconnect() {}
  reply(m: any) {
    this.msgs.forEach((f) => f(m));
  }
  drop() {
    this.discs.forEach((f) => f());
  }
}

const tick = () => new Promise((r) => setTimeout(r, 0));
const meta = {
  lib: null,
  rel: "",
  imageUrl: "https://a/b.jpg",
  pageUrl: "https://a",
  title: "T",
  tags: [],
  group: "g",
};

describe("HostClient", () => {
  it("splits 20 MiB into begin, 3 chunks, end", async () => {
    const port = new FakePort();
    const c = new HostClient(() => port);
    const bytes = new Uint8Array(20 * 1024 * 1024);
    for (let i = 0; i < bytes.length; i += 4099) bytes[i] = i % 251;
    const p = c.collect(meta, bytes);
    await tick();
    expect(port.sent[0].type).toBe("begin");
    expect(port.sent[0].size).toBe(bytes.length);
    expect(port.sent[0].v).toBe(2);
    port.reply({ id: port.sent[0].id, ok: true });
    await tick();
    await tick();
    const types = port.sent.map((m) => m.type);
    expect(types).toEqual(["begin", "chunk", "chunk", "chunk", "end"]);
    expect(port.sent.slice(1, 4).map((m) => m.seq)).toEqual([0, 1, 2]);
    const parts = port.sent
      .slice(1, 4)
      .map((m) => Uint8Array.from(Buffer.from(m.data, "base64")));
    expect(parts[0].length).toBe(CHUNK);
    const joined = new Uint8Array(parts.reduce((n, a) => n + a.length, 0));
    let o = 0;
    for (const a of parts) (joined.set(a, o), (o += a.length));
    expect(Buffer.compare(Buffer.from(joined), Buffer.from(bytes))).toBe(0);
    port.reply({ id: port.sent[4].id, ok: true, status: "saved", name: "x.jpg", place: "L" });
    const r = await p;
    expect(r).toMatchObject({ ok: true, status: "saved", name: "x.jpg" });
  });

  it("sends the second begin only after the first end is answered", async () => {
    const port = new FakePort();
    const c = new HostClient(() => port);
    const b = new Uint8Array(10);
    const p1 = c.collect(meta, b);
    const p2 = c.collect(meta, b);
    await tick();
    expect(port.sent.filter((m) => m.type === "begin").length).toBe(1);
    port.reply({ id: port.sent[0].id, ok: true });
    await tick();
    expect(port.sent.filter((m) => m.type === "begin").length).toBe(1);
    const end = port.sent.find((m) => m.type === "end");
    port.reply({ id: end.id, ok: true, status: "saved", name: "a", place: "L" });
    await p1;
    await tick();
    expect(port.sent.filter((m) => m.type === "begin").length).toBe(2);
    port.reply({ id: port.sent.at(-1).id, ok: true });
    await tick();
    port.reply({ id: port.sent.at(-1).id, ok: true, status: "exists", name: "a", place: "L" });
    expect(await p2).toMatchObject({ status: "exists" });
  });

  it("ids increase and hello/dirs work", async () => {
    const port = new FakePort();
    const c = new HostClient(() => port);
    const h = c.hello({ ext: "1.2.0", browser: "chrome", lang: "zh" });
    await tick();
    expect(port.sent[0]).toMatchObject({ type: "hello", v: 2, browser: "chrome" });
    port.reply({ id: port.sent[0].id, ok: true, v: 1, min: 1, app: "1", libs: [], inbox: "收集箱" });
    expect(await h).toMatchObject({ ok: true, inbox: "收集箱" });
    const d = c.dirs("u", "a");
    await tick();
    expect(port.sent[1]).toMatchObject({ type: "dirs", lib: "u", rel: "a" });
    expect(port.sent[1].id).not.toBe(port.sent[0].id);
    port.reply({ id: port.sent[1].id, ok: true, dirs: ["x"] });
    expect(await d).toMatchObject({ ok: true, dirs: ["x"] });
  });

  it("begin error ends the collect without chunks", async () => {
    const port = new FakePort();
    const c = new HostClient(() => port);
    const p = c.collect(meta, new Uint8Array(5));
    await tick();
    port.reply({ id: port.sent[0].id, ok: false, code: "badTarget" });
    expect(await p).toEqual({ ok: false, code: "badTarget" });
    expect(port.sent.length).toBe(1);
  });

  it("disconnect ends in-flight and queued requests with disconnected", async () => {
    const port = new FakePort();
    const c = new HostClient(() => port);
    const p1 = c.collect(meta, new Uint8Array(5));
    const p2 = c.collect(meta, new Uint8Array(5));
    await tick();
    port.drop();
    expect(await p1).toEqual({ ok: false, code: "disconnected" });
    expect(await p2).toEqual({ ok: false, code: "disconnected" });
    expect(await c.dirs("u", "")).toEqual({ ok: false, code: "disconnected" });
  });

  it("connect failure gives noHost", async () => {
    const c = new HostClient(() => {
      throw new Error("x");
    });
    expect(await c.hello({ ext: "1", browser: "chrome", lang: "en" })).toEqual({
      ok: false,
      code: "noHost",
    });
  });

  describe("timeouts", () => {
    afterEach(() => vi.useRealTimers());

    it("hello with no reply for 60 s disconnects the port", async () => {
      vi.useFakeTimers();
      const port = new FakePort();
      const spy = vi.spyOn(port, "disconnect");
      const c = new HostClient(() => port);
      const p = c.hello({ ext: "1", browser: "chrome", lang: "en" });
      await vi.advanceTimersByTimeAsync(IDLE_MS - 1);
      expect(spy).not.toHaveBeenCalled();
      await vi.advanceTimersByTimeAsync(2);
      expect(await p).toEqual({ ok: false, code: "disconnected" });
      expect(spy).toHaveBeenCalled();
      expect(c.closed).toBe(true);
    });

    it("an image with no reply for 120 s disconnects and ends the queue", async () => {
      vi.useFakeTimers();
      const port = new FakePort();
      const c = new HostClient(() => port);
      const p1 = c.collect(meta, new Uint8Array(5));
      const p2 = c.collect(meta, new Uint8Array(5));
      await vi.advanceTimersByTimeAsync(IMAGE_MS + 1);
      expect(await p1).toEqual({ ok: false, code: "disconnected" });
      expect(await p2).toEqual({ ok: false, code: "disconnected" });
    });

    it("a timely reply cancels the timer", async () => {
      vi.useFakeTimers();
      const port = new FakePort();
      const c = new HostClient(() => port);
      const p = c.dirs("u", "");
      await vi.advanceTimersByTimeAsync(10);
      port.reply({ id: port.sent[0].id, ok: true, dirs: [] });
      expect((await p).ok).toBe(true);
      await vi.advanceTimersByTimeAsync(IDLE_MS * 2);
      expect(c.closed).toBe(false);
    });
  });
});

describe("HostClient panel requests", () => {
  it("tree sends lib and returns the reply as is", async () => {
    const port = new FakePort();
    const c = new HostClient(() => port);
    const p = c.tree("u");
    await tick();
    expect(port.sent[0]).toMatchObject({ type: "tree", v: 2, lib: "u" });
    const dirs = [{ rel: "a", name: "a", depth: 0 }];
    port.reply({ id: port.sent[0].id, ok: true, dirs, truncated: false });
    expect(await p).toMatchObject({ ok: true, dirs, truncated: false });
  });
  it("reveal sends the token", async () => {
    const port = new FakePort();
    const c = new HostClient(() => port);
    const p = c.reveal("t");
    await tick();
    expect(port.sent[0]).toMatchObject({ type: "reveal", v: 2, token: "t" });
    port.reply({ id: port.sent[0].id, ok: false, code: "revealGone" });
    expect(await p).toEqual({ ok: false, code: "revealGone" });
  });
  it("hasPanel needs protocol 2", () => {
    const h = { min: 1, app: "", libs: [], inbox: "" };
    expect(hasPanel({ ...h, v: 1 } as Hello)).toBe(false);
    expect(hasPanel({ ...h, v: 2 } as Hello)).toBe(true);
  });
});
