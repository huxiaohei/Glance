import { toBase64 } from "./base64";
import {
  CHUNK,
  HOST,
  PROTO,
  type CollectMeta,
  type CollectResult,
  type Failure,
  type Hello,
  type HelloInfo,
  type Reply,
  type TreeList,
  type Request,
} from "./proto";

/** `chrome.runtime.Port` 里用到的部分。 */
export interface Port {
  postMessage(m: unknown): void;
  disconnect(): void;
  onMessage: { addListener(f: (m: any) => void): void };
  onDisconnect: { addListener(f: () => void): void };
}

const fail = (code: string): Failure => ({ ok: false, code });

/** 请求在这么久内没有应答就断开连接，当作 `disconnected`。 */
export const IDLE_MS = 60_000;
/** 单张图在途（`begin`、`end` 各自等应答）的上限。 */
export const IMAGE_MS = 120_000;

type Waiter = (r: any) => void;

/**
 * 本机通道客户端。一次只有一个请求（或一张图）在途，其余排队；
 * 连接断开时在途与排队的请求都以 `disconnected` 结束，连接失败是 `noHost`。
 */
export class HostClient {
  private port: Port | null = null;
  private dead: string | null = null;
  private nextId = 1;
  private waiters = new Map<string, Waiter>();
  private tail: Promise<unknown> = Promise.resolve();

  constructor(connect: (name: string) => Port) {
    try {
      const p = connect(HOST);
      p.onMessage.addListener((m) => this.onMessage(m));
      p.onDisconnect.addListener(() => this.onDisconnect());
      this.port = p;
    } catch {
      this.dead = "noHost";
    }
  }

  private onMessage(m: any) {
    const w = m && typeof m.id === "string" ? this.waiters.get(m.id) : undefined;
    if (w) {
      this.waiters.delete(m.id);
      w(m.ok === false ? fail(String(m.code ?? "badRequest")) : m);
    }
  }

  private onDisconnect() {
    this.dead = this.dead ?? "disconnected";
    this.port = null;
    const ws = [...this.waiters.values()];
    this.waiters.clear();
    for (const w of ws) w(fail("disconnected"));
  }

  private id(): string {
    return String(this.nextId++);
  }

  private send(req: Request) {
    this.port?.postMessage(req);
  }

  /** 发一条请求并等同 id 的应答。 */
  private ask(req: Request, limit: number = IDLE_MS): Promise<any> {
    if (this.dead || !this.port) return Promise.resolve(fail(this.dead ?? "disconnected"));
    return new Promise((resolve) => {
      const timer = setTimeout(() => this.close(), limit);
      this.waiters.set(req.id, (r) => {
        clearTimeout(timer);
        resolve(r);
      });
      try {
        this.send(req);
      } catch {
        clearTimeout(timer);
        this.waiters.delete(req.id);
        resolve(fail("disconnected"));
      }
    });
  }

  /** 连接已断开或超时关闭；之后要重新建一个客户端。 */
  get closed(): boolean {
    return this.dead !== null;
  }

  private queue<T>(job: () => Promise<T>): Promise<T> {
    const run = this.tail.then(job, job);
    this.tail = run.catch(() => undefined);
    return run;
  }

  hello(info: HelloInfo): Promise<Reply<Hello>> {
    return this.queue(() => this.ask({ type: "hello", id: this.id(), v: PROTO, ...info }));
  }

  dirs(lib: string, rel: string): Promise<Reply<{ dirs: string[] }>> {
    return this.queue(() => this.ask({ type: "dirs", id: this.id(), v: PROTO, lib, rel }));
  }

  tree(lib: string): Promise<Reply<TreeList>> {
    return this.queue(() => this.ask({ type: "tree", id: this.id(), v: PROTO, lib }));
  }

  reveal(token: string): Promise<Reply<{}>> {
    return this.queue(() => this.ask({ type: "reveal", id: this.id(), v: PROTO, token }));
  }

  collect(meta: CollectMeta, bytes: Uint8Array): Promise<Reply<CollectResult>> {
    return this.queue(async () => {
      const begin = await this.ask({ type: "begin", id: this.id(), v: PROTO, size: bytes.length, ...meta }, IMAGE_MS);
      if (!begin.ok) return begin as Failure;
      let seq = 0;
      try {
        for (let o = 0; o < bytes.length; o += CHUNK) {
          if (this.dead || !this.port) return fail(this.dead ?? "disconnected");
          this.send({ type: "chunk", id: this.id(), seq: seq++, data: toBase64(bytes.subarray(o, o + CHUNK)) });
        }
      } catch {
        // 传到一半出错：补一个 end 让主机丢弃在途数据，再报断开。
        void this.ask({ type: "end", id: this.id() }, IMAGE_MS);
        return fail("disconnected");
      }
      return (await this.ask({ type: "end", id: this.id() }, IMAGE_MS)) as Reply<CollectResult>;
    });
  }

  close() {
    this.dead = this.dead ?? "disconnected";
    const p = this.port;
    this.port = null;
    try {
      p?.disconnect();
    } catch {
      /* 已断开 */
    }
    this.onDisconnect();
  }
}
