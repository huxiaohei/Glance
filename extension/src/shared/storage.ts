/** 弹层与后台共用的存储写入（不依赖后台模块）。 */
export async function setTags(tags: string[]): Promise<void> {
  await chrome.storage.local.set({ tags });
}

/** 页面右侧的拖图面板开关，缺省开。 */
export async function getDragPanel(): Promise<boolean> {
  const v = (await chrome.storage.local.get("dragPanel")).dragPanel;
  return typeof v === "boolean" ? v : true;
}

export async function setDragPanel(on: boolean): Promise<void> {
  await chrome.storage.local.set({ dragPanel: on });
}
