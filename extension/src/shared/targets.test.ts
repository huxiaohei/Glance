import { describe, expect, it } from "vitest";
import { pruneRecent, pushRecent, targetLabel, type Target } from "./targets";
import type { Hello } from "./proto";

const t = (lib: string | null, rel = ""): Target => ({ lib, rel });

describe("targets", () => {
  it("pushRecent keeps 3, newest first, dedups, skips inbox", () => {
    let l: Target[] = [];
    l = pushRecent(l, t("a"));
    l = pushRecent(l, t("b"));
    l = pushRecent(l, t("c"));
    l = pushRecent(l, t("d"));
    expect(l).toEqual([t("d"), t("c"), t("b")]);
    l = pushRecent(l, t("b"));
    expect(l).toEqual([t("b"), t("d"), t("c")]);
    expect(pushRecent(l, t(null))).toEqual(l);
    expect(pushRecent([t("a", "x")], t("a", "y"))).toEqual([t("a", "y"), t("a", "x")]);
  });

  it("pruneRecent drops libs absent from hello", () => {
    const libs = [{ uid: "a", name: "A", offline: false }];
    expect(pruneRecent([t("a"), t("gone"), t("a", "x")], libs)).toEqual([t("a"), t("a", "x")]);
  });

  const hello: Hello = {
    v: 1,
    min: 1,
    app: "1",
    libs: [{ uid: "a", name: "图库", offline: false }],
    inbox: "收集箱",
  };
  it("targetLabel", () => {
    const msg = (k: string) => k;
    expect(targetLabel(t(null), hello, msg)).toBe("收集箱");
    expect(targetLabel(t("a"), hello, msg)).toBe("图库");
    expect(targetLabel(t("a", "角色/新"), hello, msg)).toBe("图库 / 角色/新");
  });
});

describe("dialogTargets", () => {
  const hello: any = { libs: [{ uid: "u1", name: "R", offline: false }] };
  it("inbox first, dedupes and drops removed libraries", async () => {
    const { dialogTargets } = await import("./targets");
    const r = dialogTargets(
      [{ lib: null, rel: "" }, { lib: "u1", rel: "a" }, { lib: "u1", rel: "a" }, { lib: "gone", rel: "" }],
      hello,
    );
    expect(r).toEqual([{ lib: null, rel: "" }, { lib: "u1", rel: "a" }]);
  });
});
