/** 弹层与后台共用的存储写入（不依赖后台模块）。 */
export async function setTags(tags: string[]): Promise<void> {
  await chrome.storage.local.set({ tags });
}
