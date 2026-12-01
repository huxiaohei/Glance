import { expect, it } from "vitest";
import { toBase64 } from "./base64";

it("encodes large input without stack overflow", () => {
  const b = new Uint8Array(9 * 1024 * 1024 + 1);
  for (let i = 0; i < b.length; i += 7) b[i] = i & 255;
  expect(toBase64(b)).toBe(Buffer.from(b).toString("base64"));
  expect(toBase64(new Uint8Array(0))).toBe("");
});
