import type { CollectFromMsg, ShotMsg } from "./messages";
import type { Target } from "./targets";

const isStr = (x: unknown): x is string => typeof x === "string";

export const isTarget = (t: any): t is Target => !!t && typeof t === "object" && (t.lib === null || isStr(t.lib)) && isStr(t.rel);

export const isShotMsg = (m: any): m is ShotMsg =>
  !!m && m.type === "glance:shot" && (m.mode === "region" || m.mode === "visible" || m.mode === "full") && isTarget(m.target);

export const isCollectFromMsg = (m: any): m is CollectFromMsg => !!m && m.type === "glance:collectPageFrom" && isTarget(m.target);
