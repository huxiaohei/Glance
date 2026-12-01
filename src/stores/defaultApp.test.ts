import { beforeEach, describe, expect, it, vi } from "vitest";
import { defaultAppSet, defaultAppStatus } from "../ipc/api";
import { t } from "../i18n";
import { DEFAULT_SETTINGS, useSettings } from "./settings";
import { useToast } from "./toast";
import { closeTipForNow, makeDefault, neverShowTip, refreshDefaultApp, showTip, useDefaultApp } from "./defaultApp";

vi.mock("../ipc/api");

beforeEach(() => {
  vi.clearAllMocks();
  useDefaultApp.setState({ status: null, busy: false, closed: false, waitingForSettings: false });
  useSettings.setState({ settings: { ...DEFAULT_SETTINGS } });
  useToast.setState({ current: null });
});

describe("defaultApp", () => {
  it("refresh 写入状态；查询失败时当作不支持", async () => {
    vi.mocked(defaultAppStatus).mockResolvedValue({ supported: true, isDefault: false });
    await refreshDefaultApp();
    expect(useDefaultApp.getState().status).toEqual({ supported: true, isDefault: false });
    vi.mocked(defaultAppStatus).mockRejectedValue(new Error("x"));
    await refreshDefaultApp();
    expect(useDefaultApp.getState().status).toEqual({ supported: false, isDefault: false });
    vi.mocked(defaultAppStatus).mockResolvedValue(undefined as never);
    await refreshDefaultApp();
    expect(useDefaultApp.getState().status).toEqual({ supported: false, isDefault: false });
  });

  it("showTip：支持、不是默认、设置开着、本次没关掉时才显示", () => {
    const s = (status: { supported: boolean; isDefault: boolean } | null, closed = false, tip = true) =>
      showTip({ status, busy: false, closed, waitingForSettings: false }, tip);
    expect(s({ supported: true, isDefault: false })).toBe(true);
    expect(s(null)).toBe(false);
    expect(s({ supported: false, isDefault: false })).toBe(false);
    expect(s({ supported: true, isDefault: true })).toBe(false);
    expect(s({ supported: true, isDefault: false }, true)).toBe(false);
    expect(s({ supported: true, isDefault: false }, false, false)).toBe(false);
  });

  it("macOS 设好：刷新状态并提示已设为默认", async () => {
    vi.mocked(defaultAppSet).mockResolvedValue("done");
    vi.mocked(defaultAppStatus).mockResolvedValue({ supported: true, isDefault: true });
    await makeDefault();
    expect(useDefaultApp.getState().status?.isDefault).toBe(true);
    expect(useToast.getState().current?.text).toBe(t("defaultApp.done"));
    expect(useDefaultApp.getState().busy).toBe(false);
  });

  it("Windows 打开设置：提示去设置里选择，并记下等回来再刷新", async () => {
    vi.mocked(defaultAppSet).mockResolvedValue("settings");
    await makeDefault();
    expect(useToast.getState().current?.text).toBe(t("defaultApp.winHint"));
    expect(useDefaultApp.getState().waitingForSettings).toBe(true);
  });

  it("失败或调用出错：提示手动设置", async () => {
    vi.mocked(defaultAppSet).mockResolvedValue("failed");
    vi.mocked(defaultAppStatus).mockResolvedValue({ supported: true, isDefault: false });
    await makeDefault();
    expect(useToast.getState().current?.text).toBe(t("defaultApp.failed"));
    vi.mocked(defaultAppSet).mockRejectedValue(new Error("x"));
    useToast.setState({ current: null });
    await makeDefault();
    expect(useToast.getState().current?.text).toBe(t("defaultApp.failed"));
  });

  it("暂时关闭只影响这次运行；不再提示写进设置", async () => {
    closeTipForNow();
    expect(useDefaultApp.getState().closed).toBe(true);
    neverShowTip();
    expect(useSettings.getState().settings.defaultAppTip).toBe(false);
  });
});
