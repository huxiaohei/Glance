// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { registerFileCommands } from "./fileCommands";
import { handleKeyDown } from "./useKeyboard";
import { IS_MAC } from "./keys";
import { useCatalog } from "../stores/catalog";
import { useNav } from "../stores/nav";
import { useSettings } from "../stores/settings";
import { isPromptOpen } from "../views/common/NamePrompt";
import { pasteClipboard } from "./paste";

vi.mock("../ipc/api", () => ({
  paste: vi.fn(), pasteOpen: vi.fn(), fsRename: vi.fn(), fsTrash: vi.fn(), fsUndo: vi.fn(), fsMove: vi.fn(), fsCopy: vi.fn(),
  clipboardCopyImage: vi.fn(), clipboardCopyPaths: vi.fn(), reveal: vi.fn(),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn() }));
vi.mock("./paste", async (orig) => ({ ...(await orig<typeof import("./paste")>()), pasteClipboard: vi.fn() }));
vi.mock("../views/common/NamePrompt", () => ({ isPromptOpen: vi.fn(() => false), askName: vi.fn() }));

const mod = IS_MAC ? { metaKey: true } : { ctrlKey: true };
function press(target: EventTarget, init: KeyboardEventInit = {}): boolean {
  const e = new KeyboardEvent("keydown", { key: "v", bubbles: true, cancelable: true, ...mod, ...init });
  target.dispatchEvent(e);
  return e.defaultPrevented;
}

let off = () => {};
let input: HTMLInputElement;
beforeEach(() => {
  off = registerFileCommands(IS_MAC);
  window.addEventListener("keydown", handleKeyDown);
  input = document.createElement("input");
  document.body.append(input);
  const c = useCatalog.getState();
  c.begin({ generation: 1, kind: "folder", path: "/r", name: "r", recursive: true, focus: null });
});
afterEach(() => {
  off();
  window.removeEventListener("keydown", handleKeyDown);
  document.body.innerHTML = "";
  useSettings.setState({ open: false });
  useCatalog.getState().reset();
  useNav.getState().reset();
  vi.mocked(isPromptOpen).mockReturnValue(false);
  vi.clearAllMocks();
});

describe("Mod+V 与文字输入", () => {
  it("网格里按 Mod+V：拦下默认行为并执行粘贴", () => {
    expect(press(document.body)).toBe(true);
    expect(pasteClipboard).toHaveBeenCalledTimes(1);
  });
  it("设置对话框打开时在文字框里按 Mod+V：不拦、不执行", () => {
    useSettings.setState({ open: true });
    expect(press(input)).toBe(false);
    expect(pasteClipboard).not.toHaveBeenCalled();
  });
  it("设置对话框打开时在非输入元素上按 Mod+V 也不拦", () => {
    useSettings.setState({ open: true });
    expect(press(document.body)).toBe(false);
  });
  it("重命名输入框（输入控件聚焦）里按 Mod+V：不拦、不执行", () => {
    expect(press(input)).toBe(false);
    expect(pasteClipboard).not.toHaveBeenCalled();
  });
  it("名字对话框打开时按 Mod+V：不拦、不执行", () => {
    vi.mocked(isPromptOpen).mockReturnValue(true);
    expect(press(input)).toBe(false);
    expect(press(document.body)).toBe(false);
    expect(pasteClipboard).not.toHaveBeenCalled();
  });
});
