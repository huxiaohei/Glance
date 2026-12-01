import { showToast } from "../../stores/toast";
import { annotOpenSource } from "../../ipc/api";
import type { FileId, LibrarySource } from "../../ipc/types";
import { locale, t } from "../../i18n";

/** 网址的域名；解析不了时原样显示。 */
function hostOf(url: string): string {
  try {
    return new URL(url).hostname || url;
  } catch {
    return url;
  }
}

function formatTime(ms: number): string {
  try {
    return new Intl.DateTimeFormat(locale(), { dateStyle: "medium", timeStyle: "short" }).format(ms);
  } catch {
    return "—";
  }
}

async function openSource(id: FileId): Promise<void> {
  let ok = false;
  try {
    ok = (await annotOpenSource(id)) === true;
  } catch {
    ok = false;
  }
  if (!ok) showToast({ text: t("annot.source.openFailed") });
}

/**
 * “来源”组（设计 12.3）：页面标题、域名与收集时间；没有来源时整组不出现。
 * 点域名由后端按它读到的网址交给系统浏览器打开，前端不拼网址、不传网址。
 */
export default function SourceGroup({ id, source }: { id: FileId; source: LibrarySource | null }) {
  if (!source) return null;
  return (
    <section className="details-group">
      <h3 className="details-title details-title-row">
        <span>{t("details.group.source")}</span>
        <span className="details-title-aside">{t("annot.source.collected", { time: formatTime(source.collectedMs) })}</span>
      </h3>
      {source.title !== "" && <div className="source-title">{source.title}</div>}
      <button type="button" className="source-link" title={t("annot.source.open")} onClick={() => void openSource(id)}>
        {hostOf(source.page)}
      </button>
    </section>
  );
}
