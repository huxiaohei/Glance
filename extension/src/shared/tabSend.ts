// 往页面脚本发消息。Chrome 只往加载扩展之后才打开或刷新的页面里注入声明的页面脚本，
// 之前就开着的页面里没有接收方：这时现注入一次再发，免得取图与提示都无声地失败。

const NO_RECEIVER = /Receiving end does not exist|Could not establish connection/i;

/** `frameId` 省略时发给全部框架（与 `chrome.tabs.sendMessage` 相同），补注入只进顶层框架。 */
export async function sendToTab<T = unknown>(tabId: number, msg: unknown, frameId?: number): Promise<T> {
  const send = () =>
    (frameId === undefined
      ? chrome.tabs.sendMessage(tabId, msg)
      : chrome.tabs.sendMessage(tabId, msg, { frameId })) as Promise<T>;
  try {
    return await send();
  } catch (e) {
    if (!NO_RECEIVER.test(String((e as Error)?.message ?? e))) throw e;
    try {
      await chrome.scripting.executeScript({ target: { tabId, frameIds: [frameId ?? 0] }, files: ["content.js"] });
    } catch {
      throw e; // chrome://、商店页等注入不了的页面
    }
    return await send();
  }
}
