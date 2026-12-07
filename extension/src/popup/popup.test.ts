// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Hello } from "../shared/proto";
import { connState, initPopup } from "./main";
import { renderOptions } from "../options/main";

const hello: Hello = { v: 1, min: 1, app: "1.2.0", inbox: "Inbox", libs: [{ uid: "u1", name: "Refs", offline: false }] };
let store: Record<string, any>;
let sent: any[];
let replies: { helloErr?: string; hello: Hello | null; count: number | null; dirs: Record<string, string[]> };
let root: HTMLElement;
const flush = () => new Promise((r) => setTimeout(r, 0));
const q = (s: string) => root.querySelector(s) as HTMLElement;

beforeEach(() => {
  store = {};
  sent = [];
  replies = { hello, count: 24, dirs: { "u1|": ["角色"], "u1|角色": [] } };
  (globalThis as any).chrome = {
    i18n: { getMessage: (k: string, s?: string | string[]) => [k, ...[s ?? []].flat()].join("|") },
    storage: { local: { get: async (k: string) => ({ [k]: store[k] }), set: async (o: any) => void Object.assign(store, structuredClone(o)) } },
    runtime: {
      getManifest: () => ({ version: "1.2.0" }),
      sendMessage: vi.fn(async (m: any) => {
        sent.push(m);
        if (m.type === "glance:hello") return { hello: replies.hello, helloErr: replies.helloErr ?? null, recent: [], tags: [] };
        if (m.type === "glance:countImages") return { count: replies.count };
        if (m.type === "glance:dirs") return { ok: true, dirs: replies.dirs[`${m.lib}|${m.rel}`] ?? [] };
      }),
    },
  };
  window.close = vi.fn();
  root = document.createElement("div");
  document.body.replaceChildren(root);
});

async function open() {
  await initPopup(root);
  await flush();
}

describe("连接状态", () => {
  it("已连接：绿点与文案", async () => {
    await open();
    expect(q("[data-field=status]").textContent).toBe("popup_connected");
    expect(q("[data-field=dot]").classList.contains("ok")).toBe(true);
  });
  it("hello 失败：未连接", async () => {
    replies.hello = null;
    await open();
    expect(q("[data-field=status]").textContent).toBe("popup_noHost");
    expect(q("[data-field=dot]").classList.contains("ok")).toBe(false);
    expect((q("[data-action=full]") as HTMLButtonElement).disabled).toBe(true);
  });
  it("主机回 version 失败：扩展需要更新", async () => {
    replies.hello = null;
    replies.helloErr = "version";
    await open();
    expect(q("[data-field=status]").textContent).toBe("popup_extOld");
  });
  it("两种版本过旧", () => {
    expect(connState({ ...hello, v: 0 })).toBe("hostOld");
    expect(connState(null, "version")).toBe("extOld");
    expect(connState({ ...hello, min: 3 })).toBe("extOld");
    expect(connState(hello)).toBe("ok");
  });
  it("版本过旧时文案与动作", async () => {
    replies.hello = { ...hello, min: 3 };
    await open();
    expect(q("[data-field=status]").textContent).toBe("popup_extOld");
    expect((q("[data-action=full]") as HTMLButtonElement).disabled).toBe(true);
  });
});

describe("标签", () => {
  it("后到的本页张数与 hello 重绘后保留已输入的文字", async () => {
    replies.count = 3;
    const done = initPopup(root);
    const input = q("[data-field=tag]") as HTMLInputElement;
    input.value = "半截";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    await done;
    await flush();
    expect((q("[data-field=tag]") as HTMLInputElement).value).toBe("半截");
  });
  it("回车成胶囊并立即存储，× 删除", async () => {
    await open();
    const input = q("[data-field=tag]") as HTMLInputElement;
    input.value = "角色";
    input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    await flush();
    expect(q("[data-tag=角色]")).toBeTruthy();
    expect(store.tags).toEqual(["角色"]);
    q("[data-tag=角色] [data-action=untag]").click();
    await flush();
    expect(q("[data-tag=角色]")).toBeNull();
    expect(store.tags).toEqual([]);
  });
});

describe("动作", () => {
  it("无素材库：四个动作置灰并提示", async () => {
    replies.hello = { ...hello, libs: [] };
    await open();
    for (const a of ["collect", "region", "visible", "full"]) expect((q(`[data-action=${a}]`) as HTMLButtonElement).disabled).toBe(true);
    expect(q("[data-field=needLibrary]").textContent).toBe("popup_needLibrary");
  });
  it("本页张数显示在“收集本页图片”上", async () => {
    await open();
    expect(q("[data-action=collect]").textContent).toContain("popup_actCollectCount|24");
  });
  it("本页没有脚本：依赖页面的动作置灰，可见区域不受影响，不抛错", async () => {
    replies.count = null;
    await open();
    expect((q("[data-action=collect]") as HTMLButtonElement).disabled).toBe(true);
    expect((q("[data-action=region]") as HTMLButtonElement).disabled).toBe(true);
    expect((q("[data-action=full]") as HTMLButtonElement).disabled).toBe(true);
    expect((q("[data-action=visible]") as HTMLButtonElement).disabled).toBe(false);
  });
  it("截取整页：发消息并关闭弹层", async () => {
    await open();
    q("[data-action=full]").click();
    expect(sent.at(-1)).toEqual({ type: "glance:shot", mode: "full", target: { lib: null, rel: "" } });
    expect(window.close).toHaveBeenCalled();
  });
  it("收集本页图片带目标", async () => {
    await open();
    q("[data-action=collect]").click();
    expect(sent.at(-1)).toEqual({ type: "glance:collectPageFrom", target: { lib: null, rel: "" } });
  });
});

describe("选择其他位置", () => {
  it("逐层浏览后选定，动作使用该目标", async () => {
    await open();
    const sel = q("[data-field=target]") as HTMLSelectElement;
    sel.value = "other";
    sel.dispatchEvent(new Event("change"));
    q("[data-lib=u1]").click();
    await flush();
    q("[data-dir=角色]").click();
    await flush();
    q("[data-action=confirm]").click();
    await flush();
    q("[data-action=visible]").click();
    expect(sent.at(-1)).toEqual({ type: "glance:shot", mode: "visible", target: { lib: "u1", rel: "角色" } });
  });
});

describe("说明页", () => {
  it("版本、隐私说明与不联网", async () => {
    await renderOptions(root);
    expect(q("[data-field=version]").textContent).toBe("options_version|1.2.0");
    expect(q("[data-field=privacy]").textContent).toBe("options_privacy");
    expect(q("[data-field=offline]").textContent).toBe("options_offline");
  });
});
