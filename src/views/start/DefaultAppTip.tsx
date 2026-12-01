import { IS_MAC } from "../../app/keys";
import { useDefaultAppStatus } from "../../app/useDefaultAppStatus";
import { t } from "../../i18n";
import { closeTipForNow, makeDefault, neverShowTip, showTip, useDefaultApp } from "../../stores/defaultApp";
import { useSettings } from "../../stores/settings";
import tigerPhoto from "../../assets/defaultapp/tiger_photo.webp";

/**
 * 启动页上的“设为默认看图工具”卡片：Glance 不是默认、设置里开着、这次没被关掉时显示。
 * 小老虎抱着照片的插图在左，标题、说明与两个按钮在右，右上角“×”只在这次运行里关掉。
 */
export default function DefaultAppTip() {
  useDefaultAppStatus();
  const state = useDefaultApp();
  const tipSetting = useSettings((s) => s.settings.defaultAppTip);
  if (!showTip(state, tipSetting)) return null;
  return (
    <section className="default-tip" aria-label={t("defaultApp.title")}>
      <img className="default-tip-art" src={tigerPhoto} alt="" draggable={false} />
      <div className="default-tip-text">
        <h2 className="default-tip-title">{t("defaultApp.title")}</h2>
        <p className="default-tip-body">{t(IS_MAC ? "defaultApp.body.mac" : "defaultApp.body.win")}</p>
        <div className="default-tip-actions">
          <button type="button" className="default-tip-set" disabled={state.busy} onClick={() => void makeDefault()}>
            {t("defaultApp.set")}
          </button>
          <button type="button" className="default-tip-never" onClick={neverShowTip}>
            {t("defaultApp.never")}
          </button>
        </div>
      </div>
      <button type="button" className="default-tip-close" aria-label={t("defaultApp.close")} title={t("defaultApp.close")} onClick={closeTipForNow}>
        <svg viewBox="0 0 16 16" aria-hidden="true">
          <path d="M4 4 L12 12 M12 4 L4 12" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" />
        </svg>
      </button>
    </section>
  );
}
