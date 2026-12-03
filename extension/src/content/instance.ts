// 页面脚本可能被注入第二次：声明注入之外，后台在页面里找不到接收方时会补注入（shared/tabSend.ts）。
// 已有一份活着的就让它继续干；原来那份已失效（扩展更新或重新加载后留下的）就由新的接手。

const KEY = "__glanceContentAlive";

/** 页面脚本挂的宿主元素带这个属性，接手时据此清掉失效那份留下的界面。 */
export const HOST_ATTR = "data-glance-host";

const runtimeAlive = () => {
  try {
    return Boolean(chrome.runtime?.id);
  } catch {
    return false;
  }
};

/** 返回真表示由这一份页面脚本登记监听、挂界面。 */
export function claimInstance(g: object = globalThis, alive: () => boolean = runtimeAlive, doc?: Document): boolean {
  const slot = g as Record<string, unknown>;
  const prev = slot[KEY];
  if (typeof prev === "function" && (prev as () => boolean)()) return false;
  slot[KEY] = alive;
  if (doc) for (const el of doc.querySelectorAll(`[${HOST_ATTR}]`)) el.remove();
  return true;
}
