import { beforeEach, describe, expect, it, vi } from "vitest";
import { sendToTab } from "./tabSend";

const noReceiver = () => new Error("Could not establish connection. Receiving end does not exist.");

let send: ReturnType<typeof vi.fn>;
let inject: ReturnType<typeof vi.fn>;

beforeEach(() => {
  send = vi.fn();
  inject = vi.fn(async () => []);
  (globalThis as any).chrome = { tabs: { sendMessage: send }, scripting: { executeScript: inject } };
});

describe("sendToTab", () => {
  it("页面有脚本时直接发，不注入", async () => {
    send.mockResolvedValueOnce("ok");
    await expect(sendToTab(7, { type: "x" }, 0)).resolves.toBe("ok");
    expect(send).toHaveBeenCalledWith(7, { type: "x" }, { frameId: 0 });
    expect(inject).not.toHaveBeenCalled();
  });

  it("加载扩展前就开着的页面：现注入页面脚本再发一次", async () => {
    send.mockRejectedValueOnce(noReceiver()).mockResolvedValueOnce("ok");
    await expect(sendToTab(7, { type: "x" }, 3)).resolves.toBe("ok");
    expect(inject).toHaveBeenCalledWith({ target: { tabId: 7, frameIds: [3] }, files: ["content.js"] });
    expect(send).toHaveBeenCalledTimes(2);
  });

  it("不指定框架时发给全部框架，注入只进顶层框架", async () => {
    send.mockRejectedValueOnce(noReceiver()).mockResolvedValueOnce(undefined);
    await sendToTab(7, { type: "x" });
    expect(send).toHaveBeenNthCalledWith(1, 7, { type: "x" });
    expect(inject).toHaveBeenCalledWith({ target: { tabId: 7, frameIds: [0] }, files: ["content.js"] });
  });

  it("别的错误照原样抛出，不注入", async () => {
    const e = new Error("The message port closed before a response was received.");
    send.mockRejectedValueOnce(e);
    await expect(sendToTab(7, { type: "x" }, 0)).rejects.toBe(e);
    expect(inject).not.toHaveBeenCalled();
  });

  it("注入不了的页面（如 chrome://）抛原来的错误", async () => {
    const e = noReceiver();
    send.mockRejectedValueOnce(e);
    inject.mockRejectedValueOnce(new Error("Cannot access a chrome:// URL"));
    await expect(sendToTab(7, { type: "x" }, 0)).rejects.toBe(e);
    expect(send).toHaveBeenCalledTimes(1);
  });
});
