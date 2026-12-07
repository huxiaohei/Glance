import { create } from "zustand";
import { t } from "../i18n";
import { settingsGet, settingsSet } from "../ipc/api";
import type { Settings } from "../ipc/types";
import { showToast } from "./toast";

/** 与后端 `state::settings::Settings::default()` 一致。 */
export const DEFAULT_SETTINGS: Settings = {
  theme: "dark",
  language: "system",
  includeSubdirs: true,
  defaultSort: "name",
  loopAtEnd: false,
  wheel: "zoom",
  checkUpdates: true,
  compareColumns: 4,
  compareSyncOnEnter: true,
  compareBackground: "dark",
  showKeyHints: true,
  editSaveMode: "copy",
  batchOutputDir: "_glance_output",
  defaultAppTip: true,
  extensionTip: true,
  startTab: "recents",
};

export const useSettings = create<{ settings: Settings; open: boolean }>(() => ({
  settings: DEFAULT_SETTINGS,
  /** 设置对话框是否打开 */
  open: false,
}));

/** 启动时从后端读取设置；失败则保持默认值，不抛。 */
export async function initSettings(): Promise<void> {
  try {
    const settings = await settingsGet();
    useSettings.setState({ settings });
  } catch {
    // 后端读不出时已退回默认值；前端这里同样用默认值继续
  }
}

/** 保存链：每次保存等上一次结束才发出，后端按调用顺序收到，磁盘上留下的总是最后一份。 */
let saving: Promise<void> = Promise.resolve();

/** 先改 store（立即生效），再把整份设置排进保存链；保存失败只提示，不回退，也不打断后面的保存。 */
export function updateSettings(patch: Partial<Settings>): void {
  const settings = { ...useSettings.getState().settings, ...patch };
  useSettings.setState({ settings });
  saving = saving
    .then(() => settingsSet(settings))
    .catch(() => {
      showToast({ text: t("settings.saveFailed") });
    });
}
