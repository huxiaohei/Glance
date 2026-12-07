// 与本机收件进程（src-tauri/src/collect/proto.rs）一致的协议类型。
export const PROTO = 2;
/** 本扩展还能接受的最旧协议版本。 */
export const PROTO_MIN = 1;
/** 正式构建连正式主机名；开发构建（vite --mode development）连 .dev。 */
export const HOST = import.meta.env.MODE === "development" ? "app.glance.collector.dev" : "app.glance.collector";
/** 每块的原始字节数（base64 后约 10.7 MiB，低于主机的 16 MiB 帧上限）。 */
export const CHUNK = 8 * 1024 * 1024;

export interface LibBrief {
  uid: string;
  name: string;
  offline: boolean;
}

export interface HelloInfo {
  ext: string;
  browser: "chrome" | "edge";
  lang: string;
}

export interface Hello {
  v: number;
  min: number;
  app: string;
  libs: LibBrief[];
  /** 没有默认库时主机发 `null`；旧主机可能不带这个字段。 */
  default?: string | null;
  inbox: string;
}

export interface CollectMeta {
  /** 素材库 uid；`null` 表示收集箱。 */
  lib: string | null;
  rel: string;
  imageUrl: string;
  pageUrl: string;
  title: string;
  tags: string[];
  group: string;
  shot?: string;
}

export interface CollectResult {
  status: "saved" | "exists";
  name: string;
  place: string;
  /** 在 Glance 中查看用的令牌（协议 2）。 */
  reveal?: string;
}

export interface TreeDir {
  rel: string;
  name: string;
  depth: number;
}

export interface TreeList {
  dirs: TreeDir[];
  truncated: boolean;
}

/** 主机支持 tree 与 reveal（协议 ≥ 2）。 */
export function hasPanel(hello: Hello): boolean {
  return hello.v >= 2;
}

export type Request =
  | ({ type: "hello"; id: string; v: number } & HelloInfo)
  | { type: "dirs"; id: string; v: number; lib: string; rel: string }
  | { type: "tree"; id: string; v: number; lib: string }
  | { type: "reveal"; id: string; v: number; token: string }
  | ({ type: "begin"; id: string; v: number; size: number } & CollectMeta)
  | { type: "chunk"; id: string; seq: number; data: string }
  | { type: "end"; id: string };

export type Failure = { ok: false; code: string };
export type Reply<T> = ({ ok: true } & T) | Failure;
