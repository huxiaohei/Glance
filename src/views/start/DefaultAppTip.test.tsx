// @vitest-environment jsdom
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { t } from "../../i18n";
import { defaultAppSet, defaultAppStatus } from "../../ipc/api";
import { useDefaultApp } from "../../stores/defaultApp";
import { DEFAULT_SETTINGS, useSettings } from "../../stores/settings";
import DefaultAppTip from "./DefaultAppTip";

vi.mock("../../ipc/api");

beforeEach(() => {
  vi.clearAllMocks();
  useDefaultApp.setState({ status: null, busy: false, closed: false, waitingForSettings: false });
  useSettings.setState({ settings: { ...DEFAULT_SETTINGS } });
});

const card = () => screen.queryByRole("region", { name: t("defaultApp.title") });

describe("DefaultAppTip", () => {
  it("挂载时查询；不是默认时显示标题、说明与两个按钮", async () => {
    vi.mocked(defaultAppStatus).mockResolvedValue({ supported: true, isDefault: false });
    render(<DefaultAppTip />);
    await waitFor(() => expect(card()).not.toBeNull());
    expect(defaultAppStatus).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("button", { name: t("defaultApp.set") })).toBeTruthy();
    expect(screen.getByRole("button", { name: t("defaultApp.never") })).toBeTruthy();
  });

  it("已是默认或平台不支持时什么都不显示", async () => {
    vi.mocked(defaultAppStatus).mockResolvedValue({ supported: true, isDefault: true });
    const { unmount } = render(<DefaultAppTip />);
    await waitFor(() => expect(useDefaultApp.getState().status).not.toBeNull());
    expect(card()).toBeNull();
    unmount();
    vi.mocked(defaultAppStatus).mockResolvedValue({ supported: false, isDefault: false });
    render(<DefaultAppTip />);
    await waitFor(() => expect(useDefaultApp.getState().status?.supported).toBe(false));
    expect(card()).toBeNull();
  });

  it("点“设为默认”调用后端，设好后卡片消失", async () => {
    vi.mocked(defaultAppStatus).mockResolvedValue({ supported: true, isDefault: false });
    render(<DefaultAppTip />);
    await waitFor(() => expect(card()).not.toBeNull());
    vi.mocked(defaultAppSet).mockResolvedValue("done");
    vi.mocked(defaultAppStatus).mockResolvedValue({ supported: true, isDefault: true });
    fireEvent.click(screen.getByRole("button", { name: t("defaultApp.set") }));
    await waitFor(() => expect(card()).toBeNull());
    expect(defaultAppSet).toHaveBeenCalledTimes(1);
  });

  it("“不再提示”关掉设置项；“×”只在这次关掉", async () => {
    vi.mocked(defaultAppStatus).mockResolvedValue({ supported: true, isDefault: false });
    const { unmount } = render(<DefaultAppTip />);
    await waitFor(() => expect(card()).not.toBeNull());
    fireEvent.click(screen.getByRole("button", { name: t("defaultApp.close") }));
    expect(card()).toBeNull();
    expect(useSettings.getState().settings.defaultAppTip).toBe(true);
    unmount();
    useDefaultApp.setState({ closed: false });
    render(<DefaultAppTip />);
    await waitFor(() => expect(card()).not.toBeNull());
    fireEvent.click(screen.getByRole("button", { name: t("defaultApp.never") }));
    expect(useSettings.getState().settings.defaultAppTip).toBe(false);
    expect(card()).toBeNull();
  });

  it("窗口重新获得焦点时再查一次（从系统设置回来）", async () => {
    vi.mocked(defaultAppStatus).mockResolvedValue({ supported: true, isDefault: false });
    render(<DefaultAppTip />);
    await waitFor(() => expect(card()).not.toBeNull());
    vi.mocked(defaultAppStatus).mockResolvedValue({ supported: true, isDefault: true });
    act(() => {
      window.dispatchEvent(new Event("focus"));
    });
    await waitFor(() => expect(card()).toBeNull());
    expect(defaultAppStatus).toHaveBeenCalledTimes(2);
  });
});
