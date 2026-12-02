import { describe, expect, it } from "vitest";
import { libsInvolved } from "./searchStatus";

const e = (id: number, relPath: string) => ({ id, relPath, name: relPath, size: 1, mtimeMs: 1 }) as never;

describe("libsInvolved", () => {
  it("按结果的相对路径数涉及的素材库，不在库里的不算", () => {
    const entries = new Map([[1, e(1, "A/x.jpg")], [2, e(2, "A/y.jpg")], [3, e(3, "B/z.jpg")], [4, e(4, "other/w.jpg")]]);
    const libs = [{ id: 10, rel: "A" }, { id: 11, rel: "B" }];
    expect(libsInvolved([1, 2, 3, 4], entries, libs)).toBe(2);
    expect(libsInvolved([1, 2], entries, libs)).toBe(1);
    expect(libsInvolved([4], entries, libs)).toBe(0);
    expect(libsInvolved([1], entries, [])).toBe(0);
  });
});
