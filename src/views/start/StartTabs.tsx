import { useRef } from "react";
import { t } from "../../i18n";
import type { StartTab } from "../../ipc/types";
import { useCollector } from "../../stores/collector";
import { useLibrary } from "../../stores/library";
import { updateSettings, useSettings } from "../../stores/settings";
import LibraryTab from "./LibraryTab";
import RecentList from "./RecentList";

const TABS: StartTab[] = ["recents", "libraries"];

/** 首页的“最近打开 | 素材库”两个页签，停在哪个记在设置里。 */
export default function StartTabs() {
  const active = useSettings((s) => s.settings.startTab);
  const count = useLibrary((s) => s.libraries.length);
  const inbox = useCollector((s) => s.inbox);
  const refs = useRef<Record<StartTab, HTMLButtonElement | null>>({ recents: null, libraries: null });

  const select = (tab: StartTab, focus = false) => {
    if (tab !== active) updateSettings({ startTab: tab });
    if (focus) refs.current[tab]?.focus();
  };
  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
    e.preventDefault();
    const i = TABS.indexOf(active);
    const next = TABS[(i + (e.key === "ArrowRight" ? 1 : TABS.length - 1)) % TABS.length];
    select(next, true);
  };

  return (
    <section className="start-tabs">
      <div className="start-tablist" role="tablist" onKeyDown={onKeyDown}>
        {TABS.map((tab) => (
          <button
            key={tab}
            ref={(el) => {
              refs.current[tab] = el;
            }}
            type="button"
            role="tab"
            id={`start-tab-${tab}`}
            aria-selected={active === tab}
            aria-controls={`start-panel-${tab}`}
            tabIndex={active === tab ? 0 : -1}
            className={active === tab ? "start-tab is-active" : "start-tab"}
            onClick={() => select(tab)}
          >
            {tab === "recents" ? t("start.tabRecents") : t("start.tabLibraries", { n: count })}
            {tab === "libraries" && inbox > 0 && (
              <span className="start-tab-dot" role="img" aria-label={t("start.inboxUnread", { n: inbox })} />
            )}
          </button>
        ))}
      </div>
      <div
        role="tabpanel"
        id={`start-panel-${active}`}
        aria-labelledby={`start-tab-${active}`}
        className="start-tabpanel"
      >
        {active === "recents" ? <RecentList /> : <LibraryTab />}
      </div>
    </section>
  );
}
