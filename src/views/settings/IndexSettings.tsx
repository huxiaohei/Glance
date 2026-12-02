import { useEffect, useState } from "react";
import { t } from "../../i18n";
import { indexRebuild, indexStatus, onSearchEvent } from "../../ipc/api";
import type { IndexStatus } from "../../ipc/types";
import { formatBytes } from "../../lib/formatBytes";
import { askConfirm } from "../common/ConfirmPrompt";

/** 设置里的“索引”一组（设计 6.6）：已索引数、占用空间、部分库无法自动更新的提示、清除并重建。 */
export default function IndexSettings() {
  const [status, setStatus] = useState<IndexStatus | null>(null);
  useEffect(() => {
    let live = true;
    let unlisten: (() => void) | null = null;
    Promise.resolve()
      .then(() => indexStatus())
      .then((s) => {
        if (live && s) setStatus(s);
      })
      .catch(() => {});
    const subscribe = typeof onSearchEvent === "function" ? onSearchEvent : null;
    void subscribe?.((e) => {
      if (e.type === "indexState" && live) setStatus({ indexed: e.indexed, total: e.total, bytes: e.bytes, unwatched: e.unwatched });
    })
      ?.then((fn) => {
        if (live) unlisten = fn;
        else fn();
      })
      .catch(() => {});
    return () => {
      live = false;
      unlisten?.();
    };
  }, []);

  const rebuild = async () => {
    const ok = await askConfirm({
      title: t("settings.index.rebuildTitle"),
      body: t("settings.index.rebuildBody"),
      confirm: t("settings.index.rebuildConfirm"),
    });
    if (!ok) return;
    try {
      await indexRebuild();
    } catch {
      // 失败时状态事件不会变化，保持原样
    }
  };

  return (
    <section className="settings-group">
      <h3 className="settings-cat">{t("settings.group.index")}</h3>
      {status && (
        <div className="settings-lib-meta" role="status">
          {t("settings.index.status", { indexed: status.indexed, total: status.total, size: formatBytes(status.bytes) })}
        </div>
      )}
      {status && status.unwatched > 0 && <div className="settings-error">{t("settings.index.unwatched")}</div>}
      <div className="settings-row">
        <button type="button" onClick={() => void rebuild()}>
          {t("settings.index.rebuild")}
        </button>
      </div>
    </section>
  );
}
