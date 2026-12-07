// @vitest-environment jsdom
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const dapi = vi.hoisted(() => ({ status: { supported: true, isDefault: false } }));
vi.mock("../../ipc/api", () => ({
  settingsGet: vi.fn(),
  settingsSet: vi.fn(() => Promise.resolve()),
  defaultAppStatus: vi.fn(() => Promise.resolve(dapi.status)),
  defaultAppSet: vi.fn(() => Promise.resolve("done")),
  libraryInbox: vi.fn(() => Promise.resolve("收集箱")),
  indexStatus: vi.fn(() => Promise.resolve({ indexed: 0, total: 0, bytes: 0, unwatched: 0 })),
  indexRebuild: vi.fn(() => Promise.resolve()),
  onSearchEvent: vi.fn(() => Promise.resolve(() => {})),
}));
// 素材库一组 → libraryActions 会连带载入这两个模块，它们在载入时就要用到上面没模拟的接口
vi.mock("../../app/fileOps", () => ({ errorText: vi.fn(), pickDirectory: vi.fn(), undoLast: vi.fn() }));
vi.mock("../../app/openFolder", () => ({ openFolder: vi.fn() }));
const updateSettings = vi.fn();
vi.mock("../../stores/settings", async (importOriginal) => {
  const real = await importOriginal<typeof import("../../stores/settings")>();
  return { ...real, updateSettings: (...a: Parameters<typeof real.updateSettings>) => updateSettings(...a) };
});

const { default: SettingsDialog } = await import("./SettingsDialog");
const { DEFAULT_SETTINGS, useSettings } = await import("../../stores/settings");
const { useTip } = await import("../../stores/tip");
const { t } = await import("../../i18n");
const { useDefaultApp } = await import("../../stores/defaultApp");
const { defaultAppSet } = await import("../../ipc/api");

beforeEach(() => {
  useSettings.setState({ settings: DEFAULT_SETTINGS, open: true });
});
afterEach(() => {
  useSettings.setState({ settings: DEFAULT_SETTINGS, open: false });
  updateSettings.mockClear();
});

const control = (key: Parameters<typeof t>[0]) => screen.getByLabelText(t(key)) as HTMLSelectElement & HTMLInputElement;

describe("SettingsDialog：默认看图工具", () => {
  beforeEach(() => useDefaultApp.setState({ status: null, busy: false, closed: false, waitingForSettings: false }));

  it("不是默认时显示状态与“设为默认”，点击调用后端；勾掉提醒保存 defaultAppTip: false", async () => {
    dapi.status = { supported: true, isDefault: false };
    render(<SettingsDialog />);
    expect(await screen.findByText(t("settings.defaultApp.not"))).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("defaultApp.set") }));
    await waitFor(() => expect(defaultAppSet).toHaveBeenCalled());
    fireEvent.click(control("settings.defaultAppTip"));
    expect(updateSettings).toHaveBeenCalledWith({ defaultAppTip: false });
  });

  it("已是默认时只显示状态，没有按钮", async () => {
    dapi.status = { supported: true, isDefault: true };
    render(<SettingsDialog />);
    expect(await screen.findByText(t("settings.defaultApp.is"))).toBeTruthy();
    expect(screen.queryByRole("button", { name: t("defaultApp.set") })).toBeNull();
  });

  it("平台不支持时整组不显示", async () => {
    dapi.status = { supported: false, isDefault: false };
    render(<SettingsDialog />);
    await act(async () => {});
    expect(screen.queryByText(t("settings.group.defaultApp"))).toBeNull();
  });
});

describe("SettingsDialog", () => {
  it("点“打赏”按钮：设置关闭，打赏面板打开", () => {
    render(<SettingsDialog />);
    fireEvent.click(screen.getByRole("button", { name: t("tip.entry") }));
    expect(useSettings.getState().open).toBe(false);
    expect(useTip.getState().open).toBe(true);
    useTip.setState({ open: false });
  });

  it("open 为假时不渲染", () => {
    useSettings.setState({ open: false });
    const { container } = render(<SettingsDialog />);
    expect(container.firstChild).toBeNull();
  });

  it("有 role=dialog 与 aria-modal，七个控件都能按标签文字找到", () => {
    render(<SettingsDialog />);
    const dialog = screen.getByRole("dialog", { name: t("settings.title") });
    expect(dialog.getAttribute("aria-modal")).toBe("true");
    expect(control("settings.theme").tagName).toBe("SELECT");
    expect(control("settings.language").tagName).toBe("SELECT");
    expect(control("settings.includeSubdirs").type).toBe("checkbox");
    expect(control("settings.defaultSort").tagName).toBe("SELECT");
    expect(control("settings.loopAtEnd").type).toBe("checkbox");
    expect(control("settings.wheel").tagName).toBe("SELECT");
    expect(control("settings.checkUpdates").type).toBe("checkbox");
    // 语言名不翻译
    const langs = [...control("settings.language").options].map((o) => o.textContent);
    expect(langs).toContain("简体中文");
    expect(langs).toContain("English");
    // 排序文字复用 sort.*
    const sorts = [...control("settings.defaultSort").options].map((o) => o.textContent);
    expect(sorts).toEqual([t("sort.name"), t("sort.mtime"), t("sort.size"), t("sort.shotTime")]);
  });

  it("默认排序可选拍摄时间", () => {
    render(<SettingsDialog />);
    fireEvent.change(control("settings.defaultSort"), { target: { value: "shotTime" } });
    expect(updateSettings).toHaveBeenCalledWith({ defaultSort: "shotTime" });
  });

  it("默认排序的拍摄时间选项文字（字面断言）", async () => {
    const { setLanguage, locale } = await import("../../i18n");
    const prev = locale() as Parameters<typeof setLanguage>[0];
    const check = (lang: "zh-CN" | "en", text: string) => {
      setLanguage(lang);
      const { unmount } = render(<SettingsDialog />);
      expect([...control("settings.defaultSort").options].map((o) => o.textContent)).toContain(text);
      unmount();
    };
    try {
      check("zh-CN", "拍摄时间");
      check("en", "Date taken");
    } finally {
      setLanguage(prev);
    }
  });

  it("各控件显示当前设置的值", () => {
    useSettings.setState({
      settings: { theme: "light", language: "en", includeSubdirs: false, defaultSort: "size", loopAtEnd: true, wheel: "switch", checkUpdates: true, compareColumns: 3, compareSyncOnEnter: false, compareBackground: "dark", showKeyHints: false, editSaveMode: "copy", batchOutputDir: "_glance_output", defaultAppTip: true, extensionTip: true, startTab: "recents" },
    });
    render(<SettingsDialog />);
    expect(control("settings.theme").value).toBe("light");
    expect(control("settings.language").value).toBe("en");
    expect(control("settings.includeSubdirs").checked).toBe(false);
    expect(control("settings.defaultSort").value).toBe("size");
    expect(control("settings.loopAtEnd").checked).toBe(true);
    expect(control("settings.wheel").value).toBe("switch");
    expect(control("settings.compareColumns").value).toBe("3");
    expect(control("settings.compareSyncOnEnter").checked).toBe(false);
    expect(control("settings.showKeyHints").checked).toBe(false);
  });

  it("改主题下拉框调用 updateSettings({ theme: 'light' })", () => {
    render(<SettingsDialog />);
    fireEvent.change(control("settings.theme"), { target: { value: "light" } });
    expect(updateSettings).toHaveBeenCalledWith({ theme: "light" });
  });

  it("其余控件各自调用 updateSettings", () => {
    render(<SettingsDialog />);
    fireEvent.change(control("settings.language"), { target: { value: "en" } });
    fireEvent.click(control("settings.includeSubdirs"));
    fireEvent.change(control("settings.defaultSort"), { target: { value: "mtime" } });
    fireEvent.change(control("settings.wheel"), { target: { value: "switch" } });
    expect(updateSettings.mock.calls).toEqual([
      [{ language: "en" }],
      [{ includeSubdirs: false }],
      [{ defaultSort: "mtime" }],
      [{ wheel: "switch" }],
    ]);
  });

  it("勾选“翻到最后一张时回到第一张”调用 updateSettings({ loopAtEnd: true })", () => {
    render(<SettingsDialog />);
    fireEvent.click(control("settings.loopAtEnd"));
    expect(updateSettings).toHaveBeenCalledWith({ loopAtEnd: true });
  });

  it("点遮罩和“关闭”按钮都把 open 置为假；点对话框内部不关闭", () => {
    const { container } = render(<SettingsDialog />);
    fireEvent.click(screen.getByRole("dialog"));
    expect(useSettings.getState().open).toBe(true);
    fireEvent.click(container.querySelector(".settings-backdrop")!);
    expect(useSettings.getState().open).toBe(false);

    act(() => useSettings.setState({ open: true }));
    fireEvent.click(screen.getByRole("button", { name: t("settings.close") }));
    expect(useSettings.getState().open).toBe(false);
  });

  it("打开时焦点在对话框内", () => {
    render(<SettingsDialog />);
    expect(screen.getByRole("dialog").contains(document.activeElement)).toBe(true);
  });

  it("勾掉“启动时检查更新”后保存 checkUpdates: false", () => {
    render(<SettingsDialog />);
    fireEvent.click(control("settings.checkUpdates"));
    expect(updateSettings).toHaveBeenCalledWith({ checkUpdates: false });
  });

  it("改每排张数调用 updateSettings({ compareColumns: 6 })，选项为 2 到 8", () => {
    render(<SettingsDialog />);
    const sel = control("settings.compareColumns");
    expect([...sel.options].map((o) => o.value)).toEqual(["2", "3", "4", "5", "6", "7", "8"]);
    fireEvent.change(sel, { target: { value: "6" } });
    expect(updateSettings).toHaveBeenCalledWith({ compareColumns: 6 });
  });

  it("勾掉“进入对比时开启同步缩放”保存 compareSyncOnEnter: false", () => {
    render(<SettingsDialog />);
    fireEvent.click(control("settings.compareSyncOnEnter"));
    expect(updateSettings).toHaveBeenCalledWith({ compareSyncOnEnter: false });
  });

  it("勾掉“显示快捷键提示”保存 showKeyHints: false", () => {
    render(<SettingsDialog />);
    const box = control("settings.showKeyHints");
    expect(box.type).toBe("checkbox");
    expect(box.checked).toBe(true);
    fireEvent.click(box);
    expect(updateSettings).toHaveBeenCalledWith({ showKeyHints: false });
  });

  it("edit_save_mode_option_persists", () => {
    render(<SettingsDialog />);
    const group = screen.getByRole("radiogroup", { name: t("settings.editSaveMode") });
    const copy = screen.getByRole("radio", { name: t("edit.save.copy") }) as HTMLInputElement;
    const over = screen.getByRole("radio", { name: t("edit.save.overwrite") }) as HTMLInputElement;
    expect(group.contains(copy)).toBe(true);
    expect(copy.checked).toBe(true);
    expect(over.checked).toBe(false);
    fireEvent.click(over);
    expect(updateSettings).toHaveBeenCalledWith({ editSaveMode: "overwrite" });
    act(() => useSettings.setState({ settings: { ...DEFAULT_SETTINGS, editSaveMode: "overwrite" } }));
    expect(over.checked).toBe(true);
  });

  it("batch_output_dir_validates_on_blur_and_saves_on_enter", () => {
    render(<SettingsDialog />);
    const input = control("settings.batchOutputDir") as HTMLInputElement;
    expect(input.value).toBe("_glance_output");
    fireEvent.change(input, { target: { value: "a/b" } });
    fireEvent.blur(input);
    expect(screen.getByText(t("settings.batchOutputDir.invalid"))).toBeTruthy();
    expect(updateSettings).not.toHaveBeenCalled();
    fireEvent.change(input, { target: { value: " out " } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(updateSettings).toHaveBeenCalledTimes(1);
    expect(updateSettings).toHaveBeenCalledWith({ batchOutputDir: "out" });
    expect(screen.queryByText(t("settings.batchOutputDir.invalid"))).toBeNull();
  });
});
