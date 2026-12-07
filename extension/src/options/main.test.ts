// @vitest-environment jsdom
import { beforeEach, describe, expect, it } from "vitest";
import { renderOptions } from "./main";

let store: Record<string, any>;
let root: HTMLElement;
const box = () => root.querySelector("[data-field=dragPanel]") as HTMLInputElement;

beforeEach(() => {
  store = {};
  (globalThis as any).chrome = {
    i18n: { getMessage: (k: string) => k },
    storage: {
      local: {
        get: async (k: string) => ({ [k]: store[k] }),
        set: async (o: any) => void Object.assign(store, structuredClone(o)),
      },
    },
    runtime: { getManifest: () => ({ version: "1.2.0" }) },
  };
  root = document.createElement("div");
  document.body.replaceChildren(root);
});

describe("拖图面板开关", () => {
  it("缺省勾选", async () => {
    await renderOptions(root);
    expect(box().checked).toBe(true);
  });
  it("存储为 false 时未勾选", async () => {
    store.dragPanel = false;
    await renderOptions(root);
    expect(box().checked).toBe(false);
  });
  it("取消勾选后存入 false，再勾回存入 true", async () => {
    await renderOptions(root);
    box().click();
    await new Promise((r) => setTimeout(r, 0));
    expect(store.dragPanel).toBe(false);
    box().click();
    await new Promise((r) => setTimeout(r, 0));
    expect(store.dragPanel).toBe(true);
  });
  it("文案走 i18n", async () => {
    await renderOptions(root);
    expect(box().closest("label")?.textContent).toBe("options_dragPanel");
  });
  it("读取失败回落为勾选，其余内容照常渲染", async () => {
    (globalThis as any).chrome.storage.local.get = async () => {
      throw new Error("boom");
    };
    await renderOptions(root);
    expect(box().checked).toBe(true);
    expect(root.querySelector("[data-field=version]")).not.toBeNull();
    expect(root.querySelector("[data-field=offline]")).not.toBeNull();
  });
  it("写入失败时恢复复选框且不出未处理拒绝", async () => {
    await renderOptions(root);
    (globalThis as any).chrome.storage.local.set = async () => {
      throw new Error("boom");
    };
    box().click();
    await new Promise((r) => setTimeout(r, 0));
    expect(box().checked).toBe(true);
  });
});
