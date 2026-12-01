import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { expect, it } from "vitest";

const rd = (p: string) => readFileSync(new URL(p, import.meta.url), "utf8");

it("manifest key yields the DEV_ID in ids.rs", () => {
  const key = JSON.parse(rd("../manifest.json")).key as string;
  const hash = createHash("sha256").update(Buffer.from(key, "base64")).digest().subarray(0, 16);
  let id = "";
  for (const b of hash) id += String.fromCharCode(97 + (b >> 4)) + String.fromCharCode(97 + (b & 15));
  const rust = rd("../../src-tauri/src/collect/ids.rs");
  const m = /DEV_ID: &str = "([a-p]{32})"/.exec(rust);
  expect(m?.[1]).toBe(id);
});

it("manifest key equals dev-key.txt", () => {
  expect(JSON.parse(rd("../manifest.json")).key).toBe(rd("../dev-key.txt").trim());
});

it("locales have identical key sets", () => {
  const a = Object.keys(JSON.parse(rd("../_locales/zh_CN/messages.json"))).sort();
  const b = Object.keys(JSON.parse(rd("../_locales/en/messages.json"))).sort();
  expect(a).toEqual(b);
});
