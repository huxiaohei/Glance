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

function Thumbs({ keys }: { keys: string[] }) {
  const slots = Array.from({ length: THUMB_SLOTS }, (_, i) => keys[i]);
  return (
    <span className="recent-thumbs">
      {slots.map((key, i) => (
        <span key={i} className="recent-thumb">
          {key !== undefined && (
            <img key={key} src={thumbKeyUrl(key)} loading="lazy" alt="" draggable={false} onError={hideOnError} />
          )}
        </span>
      ))}
    </span>
  );
}

function LibraryRow({ lib }: { lib: LibraryInfo }) {
  const offline = lib.state === "offline";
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
        <Thumbs keys={lib.thumbs} />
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

/** 默认库下面的收集箱：外观与库行一致（缩略图、路径、张数），未读数显示在张数前。 */
function InboxRow({ lib }: { lib: LibraryInfo }) {
  const inbox = useCollector((s) => s.inbox);
  const offline = lib.state === "offline";
  const info = lib.inbox;
  return (
    <li className={offline ? "recent-item start-lib-row start-lib-inbox is-missing" : "recent-item start-lib-row start-lib-inbox"}>
      <button
        type="button"
        className="recent-main start-lib-main"
        title={info?.path}
        aria-disabled={offline}
        onClick={() => {
          if (!offline) void useCollector.getState().openInbox();
        }}
      >
        <Thumbs keys={info?.thumbs ?? []} />
        <span className="recent-text">
          <span className="recent-name">{t("sidebar.inbox")}</span>
          {info && <span className="recent-path">{info.path}</span>}
        </span>
        {inbox > 0 && (
          <span className="start-lib-unread" title={t("start.inboxUnread", { n: inbox })}>
            {inbox}
          </span>
        )}
        {info && info.count !== null && <span className="recent-count">{t("start.count", { n: info.count })}</span>}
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
            ? [<LibraryRow key={lib.id} lib={lib} />, <InboxRow key={`inbox-${lib.id}`} lib={lib} />]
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
