import { useRef } from "react";
import { enterDupSession } from "../../app/searchActions";
import { t } from "../../i18n";
import type { DupMode } from "../../ipc/types";
import { closeDupDialog, useDupDialog } from "../../stores/dupDialog";
import { useSettings } from "../../stores/settings";
import { useModalFocus } from "../common/useModalFocus";

/** 查重前的小对话框（设计 10.6）：选“完全相同”或“几乎相同”，选定后关闭并开始查找。Esc 在 useKeyboard 里关闭。 */
export default function DupDialog() {
  const lib = useDupDialog((s) => s.lib);
  const box = useRef<HTMLDivElement>(null);
  useModalFocus(box, lib !== null);
  if (!lib) return null;

  const start = (mode: DupMode) => {
    closeDupDialog();
    // 从设置里打开时，结果在网格里：先收起设置
    useSettings.setState({ open: false });
    void enterDupSession(lib.id, mode);
  };

  return (
    <div className="dup-backdrop" onClick={closeDupDialog}>
      <div
        ref={box}
        className="dup-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="dup-title"
        tabIndex={-1}
        onClick={(e) => e.stopPropagation()}
      >
        <h2 id="dup-title" className="dup-title">{t("dup.title")}</h2>
        <p className="dup-target">{t("dup.target", { name: lib.name })}</p>
        <div className="dup-options">
          <button type="button" className="dup-option" onClick={() => start("exact")}>
            <span className="dup-option-name">{t("dup.exact")}</span>
            <span className="dup-option-desc">{t("dup.exactDesc")}</span>
          </button>
          <button type="button" className="dup-option" onClick={() => start("near")}>
            <span className="dup-option-name">{t("dup.near")}</span>
            <span className="dup-option-desc">{t("dup.nearDesc")}</span>
          </button>
        </div>
        <div className="dup-actions">
          <button type="button" onClick={closeDupDialog}>{t("dup.close")}</button>
        </div>
      </div>
    </div>
  );
}
