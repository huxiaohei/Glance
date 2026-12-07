import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { ERR_CODES, errorMessageKey } from "./errors";

const load = (l: string) =>
  JSON.parse(readFileSync(new URL(`../../_locales/${l}/messages.json`, import.meta.url), "utf8"));

describe("errors", () => {
  it("every code has a key in both locales", () => {
    for (const l of ["zh_CN", "en"]) {
      const m = load(l);
      for (const c of ERR_CODES) expect(m[errorMessageKey(c)]?.message, `${l} ${c}`).toBeTruthy();
      expect(m[errorMessageKey("???")]?.message).toBeTruthy();
    }
  });
  it("covers host codes", () => {
    for (const c of ["noLibrary", "sequence", "badRequest", "unknownRequest", "disconnected", "noHost", "fetchFailed", "revealGone", "revealFailed"])
      expect(ERR_CODES).toContain(c);
  });
});
