// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { editClose, editOpen, editParamsGet, editPreview, editResultUrl } from "../../ipc/api";
import { useCatalog } from "../../stores/catalog";
import { useEditUi } from "../../stores/editUi";
import { useNav } from "../../stores/nav";
import { registerEditCommands } from "./editCommands";
import { handleKeyDown, handleKeyUp, releaseHeld } from "../../app/useKeyboard";

vi.mock("../../ipc/api");

let off: (() => void) | null = null;
beforeEach(() => {
  vi.mocked(editParamsGet).mockRejectedValue("none");
  vi.mocked(editOpen).mockResolvedValue({
    session: 7, width: 10, height: 10, proxyW: 10, proxyH: 10, srcFormat: "jpeg", hasAlpha: false, fileSize: 1, overwriteAllowed: true,
  });
  vi.mocked(editClose).mockResolvedValue();
  vi.mocked(editPreview).mockResolvedValue(null);
  vi.mocked(editResultUrl).mockReturnValue("glance://x");
  useCatalog.getState().reset();
  useCatalog.getState().begin({ generation: 1, kind: "folder", path: "/p", name: "p", recursive: true, focus: null });
  useNav.getState().reset();
  useNav.getState().openSingle(2);
  off = registerEditCommands();
});
afterEach(() => {
  off?.();
  off = null;
  useEditUi.getState().close();
  vi.clearAllMocks();
});

describe("按住 Shift 查看原图", () => {
  const down = () => handleKeyDown(new KeyboardEvent("keydown", { key: "Shift", shiftKey: true }));
  const up = () => handleKeyUp(new KeyboardEvent("keyup", { key: "Shift" }));
  afterEach(() => releaseHeld());

  it("压缩页按住 Shift 显示原图，松开恢复", async () => {
    await useEditUi.getState().open(2, { tab: "compress" });
    down();
    expect(useEditUi.getState().showOriginal).toBe(true);
    up();
    expect(useEditUi.getState().showOriginal).toBe(false);
  });

  it("裁剪页不响应（Shift 留给锁定比例）", async () => {
    await useEditUi.getState().open(2, { tab: "crop" });
    down();
    expect(useEditUi.getState().showOriginal).toBe(false);
  });

  it("焦点在面板里的数字输入框时不响应，在滑块上时响应", async () => {
    await useEditUi.getState().open(2, { tab: "compress" });
    const panel = document.createElement("div");
    panel.className = "edit-panel";
    const num = document.createElement("input");
    num.type = "number";
    const range = document.createElement("input");
    range.type = "range";
    panel.append(num, range);
    document.body.append(panel);
    try {
      num.focus();
      down();
      expect(useEditUi.getState().showOriginal).toBe(false);
      range.focus();
      const e = new KeyboardEvent("keydown", { key: "Shift", shiftKey: true });
      Object.defineProperty(e, "target", { value: range });
      handleKeyDown(e);
      expect(useEditUi.getState().showOriginal).toBe(true);
    } finally {
      panel.remove();
    }
  });
});

describe("编辑会话的收尾", () => {
  it("pagehide_closes_edit_session", async () => {
    await useEditUi.getState().open(2);
    expect(useEditUi.getState().status).toBe("ready");
    window.dispatchEvent(new Event("pagehide"));
    expect(editClose).toHaveBeenCalledWith(7);
    expect(useEditUi.getState().status).toBe("idle");
  });

  it("保存进行中 pagehide 不关会话", async () => {
    await useEditUi.getState().open(2);
    useEditUi.setState({ status: "saving" });
    window.dispatchEvent(new Event("pagehide"));
    expect(editClose).not.toHaveBeenCalled();
  });

  it("注销后 pagehide 不再关会话", async () => {
    off?.();
    off = null;
    await useEditUi.getState().open(2);
    window.dispatchEvent(new Event("pagehide"));
    expect(editClose).not.toHaveBeenCalled();
  });
});
