import type { SyntheticEvent } from "react";
import { showStartLibraryMenu } from "../../app/contextMenu";
import { createLibrary } from "../../app/createLibrary";
import { openLibrary, pickAndAddLibrary } from "../../app/libraryActions";
import { t } from "../../i18n";
import type { LibraryInfo } from "../../ipc/types";
import { thumbKeyUrl } from "../../lib/glanceUrl";
import { useCollector } from "../../stores/collector";
import { useLibrary } from "../../stores/library";

const THUMB_SLOTS = 4;

function hideOnError(e: SyntheticEvent<HTMLImageElement>) {
  e.currentTarget.hidden = true;
}

function LibraryRow({ lib }: { lib: LibraryInfo }) {
  const offline = lib.state === "offline";
  const slots = Array.from({ length: THUMB_SLOTS }, (_, i) => lib.thumbs[i]);
  return (
    <li className={offline ? "recent-item start-lib-row is-missing" : "recent-item start-lib-row"}>
      <button
        type="button"
        className="recent-main start-lib-main"
        title={lib.path}
        aria-disabled={offline}
        onClick={() => {
          if (!offline) void openLibrary(lib.id);
        }}
        onContextMenu={(e) => {
          e.preventDefault();
          showStartLibraryMenu(lib);
        }}
      >
        <span className="recent-thumbs">
          {slots.map((key, i) => (
            <span key={i} className="recent-thumb">
              {key !== undefined && (
                <img key={key} src={thumbKeyUrl(key)} loading="lazy" alt="" draggable={false} onError={hideOnError} />
              )}
            </span>
          ))}
        </span>
        <span className="recent-text">
          <span className="recent-name">
            {lib.name}
            {lib.isDefault && <span className="start-lib-badge">{t("start.defaultLib")}</span>}
          </span>
          <span className="recent-path">{lib.path}</span>
        </span>
        {lib.count !== null && <span className="recent-count">{t("start.count", { n: lib.count })}</span>}
      </button>
    </li>
  );
}

function InboxRow({ offline }: { offline: boolean }) {
  const inbox = useCollector((s) => s.inbox);
  return (
    <li className={offline ? "recent-item start-lib-row start-lib-inbox is-missing" : "recent-item start-lib-row start-lib-inbox"}>
      <button
        type="button"
        className="recent-main start-lib-main"
        aria-disabled={offline}
        onClick={() => {
          if (!offline) void useCollector.getState().openInbox();
        }}
      >
        <span className="recent-text">
          <span className="recent-name">{t("sidebar.inbox")}</span>
        </span>
        {inbox > 0 && <span className="start-lib-unread">{inbox}</span>}
      </button>
    </li>
  );
}

/** 首页“素材库”页签：每个库一行（外观与最近打开一致），默认库下面是收集箱；没有库时给引导。 */
export default function LibraryTab() {
  const libraries = useLibrary((s) => s.libraries);
  if (libraries.length === 0) {
    return (
      <div className="start-lib-empty">
        <p>{t("start.libIntro")}</p>
        <div className="start-lib-actions">
          <button type="button" className="primary" onClick={() => void createLibrary()}>{t("start.newLibrary")}</button>
          <button type="button" onClick={() => void pickAndAddLibrary()}>{t("start.useFolderAsLibrary")}</button>
        </div>
      </div>
    );
  }
  return (
    <section className="recent">
      <ul className="recent-list">
        {libraries.flatMap((lib) =>
          lib.isDefault
            ? [<LibraryRow key={lib.id} lib={lib} />, <InboxRow key={`inbox-${lib.id}`} offline={lib.state === "offline"} />]
            : [<LibraryRow key={lib.id} lib={lib} />],
        )}
      </ul>
      <div className="start-lib-actions">
        <button type="button" className="start-lib-link" onClick={() => void createLibrary()}>{t("start.newLibrary")}</button>
        <button type="button" className="start-lib-link" onClick={() => void pickAndAddLibrary()}>{t("start.useFolderAsLibrary")}</button>
      </div>
    </section>
  );
}
