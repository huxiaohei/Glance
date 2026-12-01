import { PROTO, PROTO_MIN, type Hello } from "./proto";

export type Conn = "checking" | "ok" | "noHost" | "hostOld" | "extOld";

/**
 * 连接状态。扩展的协议版本低于主机的最低版本时，主机直接回 `{ok:false, code:"version"}`（没有 hello），
 * 记作 `helloErr`；主机更旧时 hello 成功，但它的 `v` 低于我们的最低版本；主机回了 hello 而它的 `min` 高于我们的版本也算扩展过旧。
 */
export function connState(hello: Hello | null, helloErr?: string | null): Conn {
  if (!hello) return helloErr === "version" ? "extOld" : "noHost";
  if (hello.v < PROTO_MIN) return "hostOld";
  if (PROTO < hello.min) return "extOld";
  return "ok";
}
