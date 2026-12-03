import { expect, it } from "vitest";
// @ts-expect-error 纯 mjs 脚本，没有类型声明
import { manifestForStore } from "./manifestForStore.mjs";

const withKey = JSON.stringify(
  {
    manifest_version: 3,
    name: "Glance",
    version: "1.2.0",
    key: "MIIBIjANBg",
    permissions: ["contextMenus", "nativeMessaging"],
    host_permissions: ["<all_urls>"],
  },
  null,
  2,
);

it("去掉 key，其余字段不变", () => {
  const out = JSON.parse(manifestForStore(withKey));
  expect("key" in out).toBe(false);
  const { key: _k, ...rest } = JSON.parse(withKey);
  expect(out).toEqual(rest);
  expect(out.permissions).toEqual(["contextMenus", "nativeMessaging"]);
  expect(out.host_permissions).toEqual(["<all_urls>"]);
});

it("没有 key 时原样返回", () => {
  const text = '{"name":"Glance",   "version":"1.2.0"}\n';
  expect(manifestForStore(text)).toBe(text);
});
