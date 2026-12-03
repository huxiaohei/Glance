import { useEffect } from "react";
import { IS_MAC } from "../../app/keys";
import { t, locale, type MessageKey } from "../../i18n";
import { collectorOpenStore } from "../../ipc/api";
import type { CollectorBrowser, CollectorStatus } from "../../ipc/types";
import { useCollector } from "../../stores/collector";
import { Check } from "./SettingsDialog";

function statusText(s: CollectorStatus): string {
  switch (s.state) {
    case "connected": {
      let time = "";
      try {
        time = new Intl.DateTimeFormat(locale(), { dateStyle: "medium", timeStyle: "short" }).format(new Date(s.lastSeenMs));
      } catch {
        time = String(s.lastSeenMs);
      }
      return t("settings.collector.connected", { time, ext: s.ext });
    }
    default:
      return t(`settings.collector.${s.state}` as MessageKey);
  }
}

/** 设置里的“浏览器扩展”一组（设计 10）：连接状态、商店入口、修复连接。 */
export default function CollectorSettings() {
  const status = useCollector((s) => s.status);
  const storeReady = useCollector((s) => s.storeReady);
  useEffect(() => {
    void useCollector.getState().refresh();
  }, []);

  const store = (b: CollectorBrowser, label: MessageKey) => {
    const ready = storeReady[b];
    return (
      <span className="settings-collector-store">
        <button type="button" data-act={b} disabled={!ready} onClick={() => void Promise.resolve(collectorOpenStore(b)).catch(() => {})}>
          {t(label)}
        </button>
        {!ready && <span className="settings-collector-soon">{t("settings.collector.soon")}</span>}
      </span>
    );
  };

  const repairable = status?.state === "needsRepair";
  return (
    <section className="settings-group">
      <h3 className="settings-cat">{t("settings.group.collector")}</h3>
      <p className="settings-collector-status" role="status">{status ? statusText(status) : ""}</p>
      {status?.state === "needsRepair" && status.reason === "transient" && (
        <p className="settings-collector-hint">{t("settings.collector.transient")}</p>
      )}
      {IS_MAC && <p className="settings-collector-hint">{t("settings.collector.macHint")}</p>}
      <div className="settings-row settings-lib-buttons">
        {store("chrome", "settings.collector.chrome")}
        {store("edge", "settings.collector.edge")}
        <button type="button" data-act="repair" disabled={!repairable} onClick={() => void useCollector.getState().repair()}>
          {t("settings.collector.repair")}
        </button>
      </div>
      <Check id="settings-extension-tip" label="settings.extensionTip" field="extensionTip" />
    </section>
  );
}
