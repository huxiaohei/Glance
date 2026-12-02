import { useEffect, useRef, useState } from "react";
import { showLibraryMenu } from "../../app/contextMenu";
import { pickAndAddLibrary, removeLibrary, setDefaultLibrary, setInboxName } from "../../app/libraryActions";
import { t, type MessageKey } from "../../i18n";
import { libraryInbox } from "../../ipc/api";
import type { LibraryInfo } from "../../ipc/types";
import { useLibrary } from "../../stores/library";
import { useSettings } from "../../stores/settings";
import { useTagManager } from "../../stores/tagManager";

function LibraryRow({ lib }: { lib: LibraryInfo }) {
  const offline = lib.state === "offline";
  return (
    <div
      className={offline ? "settings-lib settings-lib-offline" : "settings-lib"}
      onContextMenu={(e) => {
        e.preventDefault();
        showLibraryMenu(lib);
      }}
    >
      <div className="settings-lib-main">
        <div className="settings-lib-name">
          <span>{lib.name}</span>
          {lib.isDefault && <span className="settings-lib-badge">{t("settings.library.default")}</span>}
        </div>
        {/* 路径仅用于显示 */}
        <div className="settings-lib-path" title={lib.path}>{lib.path}</div>
        <div className="settings-lib-meta">
          {offline ? t("settings.library.offline") : lib.count !== null ? t("settings.library.count", { n: lib.count }) : null}
        </div>
      </div>
      <div className="settings-lib-actions">
        {!lib.isDefault && (
          <button type="button" data-act="default" onClick={() => void setDefaultLibrary(lib.id)}>
            {t("settings.library.setDefault")}
          </button>
        )}
        <button type="button" data-act="remove" onClick={() => void removeLibrary(lib.id)}>
          {t("settings.library.remove")}
        </button>
      </div>
    </div>
  );
}

/** 收集箱文件夹名：打开时向后端要当前值；失焦或回车时保存，不合法显示错误、保留输入。 */
function InboxInput() {
  const [saved, setSaved] = useState<string | null>(null);
  const [text, setText] = useState("");
  const [error, setError] = useState<MessageKey | null>(null);
  // 刚提交过的文字：回车之后紧跟着的失焦不再提交一次（不合法的也不重复报）
  const tried = useRef<string | null>(null);
  useEffect(() => {
    let live = true;
    Promise.resolve()
      .then(() => libraryInbox())
      .then((name) => {
        if (!live || typeof name !== "string") return;
        setSaved(name);
        setText(name);
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, []);

  const commit = async () => {
    if (saved === null || text === saved || text === tried.current) return;
    tried.current = text;
    const r = await setInboxName(text);
    if ("code" in r) {
      setError(`library.err.${r.code}` as MessageKey);
      return;
    }
    setError(null);
    setSaved(r.name);
    setText(r.name);
  };

  return (
    <div className="settings-field">
      <div className="settings-row">
        <label htmlFor="settings-inbox">{t("settings.library.inbox")}</label>
        <input
          id="settings-inbox"
          type="text"
          value={text}
          disabled={saved === null}
          aria-invalid={error !== null}
          onChange={(e) => {
            setText(e.target.value);
            setError(null);
            tried.current = null;
          }}
          onBlur={() => void commit()}
          onKeyDown={(e) => {
            if (e.key === "Enter") void commit();
          }}
        />
      </div>
      {error && (
        <div className="settings-error" role="alert">
          {t(error)}
        </div>
      )}
    </div>
  );
}

/** 设置对话框里的“素材库”一组（设计 12.7）：列表、添加、设为默认、移除、收集箱名字、管理标签。 */
export default function LibrarySettings() {
  const libraries = useLibrary((s) => s.libraries);
  return (
    <section className="settings-group">
      <h3 className="settings-cat">{t("settings.group.library")}</h3>
      {libraries.length === 0 ? (
        <p className="settings-lib-empty">{t("settings.library.empty")}</p>
      ) : (
        <div className="settings-libs">
          {libraries.map((lib) => <LibraryRow key={lib.id} lib={lib} />)}
        </div>
      )}
      <div className="settings-row settings-lib-buttons">
        <button type="button" onClick={() => void pickAndAddLibrary()}>
          {t("settings.library.add")}
        </button>
        <button
          type="button"
          onClick={() => {
            useSettings.setState({ open: false });
            useTagManager.getState().show();
          }}
        >
          {t("settings.library.manageTags")}
        </button>
      </div>
      <InboxInput />
    </section>
  );
}
