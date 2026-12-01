import { create } from "zustand";
import { t } from "../i18n";
import { defaultAppSet, defaultAppStatus } from "../ipc/api";
import type { DefaultAppStatus } from "../ipc/types";
import { updateSettings } from "./settings";
import { showToast } from "./toast";

/**
 * 默认看图工具：状态（null = 还没查过）、“设为默认”进行中、本次运行里是否暂时关掉了启动页提示、
 * Windows 上是否刚打开过系统设置（回到窗口时再查一次）。
 */
export interface DefaultAppState {
  status: DefaultAppStatus | null;
  busy: boolean;
  closed: boolean;
  waitingForSettings: boolean;
}

export const useDefaultApp = create<DefaultAppState>(() => ({
  status: null,
  busy: false,
  closed: false,
  waitingForSettings: false,
}));

const UNSUPPORTED: DefaultAppStatus = { supported: false, isDefault: false };

/** 重新查询；查不到当作不支持（界面上什么都不显示）。 */
export async function refreshDefaultApp(): Promise<void> {
  let status: DefaultAppStatus;
  try {
    const got = await defaultAppStatus();
    status = typeof got?.supported === "boolean" && typeof got.isDefault === "boolean" ? got : UNSUPPORTED;
  } catch {
    status = UNSUPPORTED;
  }
  useDefaultApp.setState({ status, waitingForSettings: false });
}

/** 启动页提示是否显示：平台支持、不是默认、设置里开着、这次没被暂时关掉。 */
export function showTip(s: DefaultAppState, tipSetting: boolean): boolean {
  return tipSetting && !s.closed && s.status?.supported === true && !s.status.isDefault;
}

/** 设为默认：macOS 直接设好并提示；Windows 打开系统设置并提示去那里选择，回到窗口时再查；失败提示手动设置。 */
export async function makeDefault(): Promise<void> {
  if (useDefaultApp.getState().busy) return;
  useDefaultApp.setState({ busy: true });
  try {
    const outcome = await Promise.resolve().then(defaultAppSet).catch(() => "failed" as const);
    if (outcome === "settings") {
      useDefaultApp.setState({ waitingForSettings: true });
      showToast({ text: t("defaultApp.winHint") });
      return;
    }
    await refreshDefaultApp();
    const ok = outcome === "done" && useDefaultApp.getState().status?.isDefault === true;
    showToast({ text: t(ok ? "defaultApp.done" : "defaultApp.failed") });
  } finally {
    useDefaultApp.setState({ busy: false });
  }
}

/** 启动页提示的“×”：只在这次运行里不再显示。 */
export function closeTipForNow(): void {
  useDefaultApp.setState({ closed: true });
}

/** “不再提示”：写进设置（设置对话框里可以再打开）。 */
export function neverShowTip(): void {
  updateSettings({ defaultAppTip: false });
}
