import { useEffect } from "react";
import { showExtensionTip } from "../../lib/extensionTip";
import { t } from "../../i18n";
import { collectorOpenStore } from "../../ipc/api";
import { useCollector } from "../../stores/collector";
import { useLibrary } from "../../stores/library";
import { updateSettings, useSettings } from "../../stores/settings";

/** 收集箱里的“安装浏览器扩展”横幅；窗口重新获得焦点时刷新连接状态（刚装好回来就消失）。 */
export default function ExtensionTip() {
  const rootIsInbox = useLibrary((s) => s.rootIsInbox);
  const status = useCollector((s) => s.status);
  const storeReady = useCollector((s) => s.storeReady);
  const enabled = useSettings((s) => s.settings.extensionTip);
  const watching = rootIsInbox && enabled;
  useEffect(() => {
    if (!watching) return;
    void useCollector.getState().refresh();
    const onFocus = () => void useCollector.getState().refresh();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [watching]);
  if (!showExtensionTip({ rootIsInbox, status, storeReady, enabled })) return null;
  const open = (b: "chrome" | "edge") => void Promise.resolve(collectorOpenStore(b)).catch(() => {});
  return (
    <div className="ext-tip" role="note">
      <span className="ext-tip-text">{t("extTip.text")}</span>
      <span className="ext-tip-actions">
        {storeReady.chrome && (
          <button type="button" onClick={() => open("chrome")}>{t("extTip.chrome")}</button>
        )}
        {storeReady.edge && (
          <button type="button" onClick={() => open("edge")}>{t("extTip.edge")}</button>
        )}
        <button type="button" className="ext-tip-dismiss" onClick={() => updateSettings({ extensionTip: false })}>
          {t("extTip.dismiss")}
        </button>
      </span>
    </div>
  );
}
