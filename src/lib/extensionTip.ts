import type { CollectorStatus } from "../ipc/types";

/** 收集箱里的“安装浏览器扩展”横幅是否显示：在收集箱、确定没装、至少一个商店可去、设置里开着。 */
export function showExtensionTip(a: {
  rootIsInbox: boolean;
  status: CollectorStatus | null;
  storeReady: { chrome: boolean; edge: boolean };
  enabled: boolean;
}): boolean {
  return a.enabled && a.rootIsInbox && a.status?.state === "notInstalled" && (a.storeReady.chrome || a.storeReady.edge);
}
