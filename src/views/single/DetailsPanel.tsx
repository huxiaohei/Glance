import { useEffect, type ReactNode } from "react";
import { locale, t, type MessageKey } from "../../i18n";
import type { FileId, ImageDetails } from "../../ipc/types";
import { formatBytes } from "../../lib/formatBytes";
import { hasSize } from "../../lib/deriveList";
import { useSingleEntry } from "../../app/singleSource";
import { noteAnimated } from "../../stores/animated";
import { IS_MAC } from "../../app/keys";
import { copyCoords, showInMaps } from "../../app/gpsActions";
import { useImageDetails } from "./useImageDetails";
import AnnotGroup from "./AnnotGroup";
import SourceGroup from "./SourceGroup";
import ColorsGroup from "./ColorsGroup";
import AiGroup from "./AiGroup";
import { useAnnotFull, useInLibrary } from "./useAnnotFull";

function Row({ label, children, selectable }: { label: string; children: ReactNode; selectable?: boolean }) {
  return (
    <div className="details-row">
      <div className="details-label">{label}</div>
      <div className={`details-value${selectable ? " details-path" : ""}`}>{children}</div>
    </div>
  );
}

function Group({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="details-group">
      <h3 className="details-title">{title}</h3>
      {children}
    </section>
  );
}

const dpiText = ([x, y]: [number, number]) => (x === y ? `${x}` : `${x} × ${y}`);

function colorText(d: ImageDetails): string | null {
  const parts = [d.color, d.bitDepth !== null ? t("details.bits", { n: d.bitDepth }) : null].filter(
    (x): x is string => x !== null,
  );
  return parts.length ? parts.join(" · ") : null;
}

let dateFmt: { tag: string; fmt: Intl.DateTimeFormat } | null = null;

/** 修改时间的显示文字。格式化对象按语言缓存（语言变了才重建）；时间无效或格式化抛错时显示 —。 */
function formatModified(ms: number): string {
  try {
    if (!Number.isFinite(ms)) return "—";
    const tag = locale();
    if (!dateFmt || dateFmt.tag !== tag) {
      dateFmt = { tag, fmt: new Intl.DateTimeFormat(tag, { dateStyle: "medium", timeStyle: "short" }) };
    }
    return dateFmt.fmt.format(ms);
  } catch {
    return "—";
  }
}

/** 右侧详细信息面板：标注、来源、主色、AI 生图信息（有才出现）、文件、图像、拍摄信息、位置；缺失的项不显示。顺序按需求第 7 节。 */
export default function DetailsPanel({ id }: { id: FileId }) {
  const entry = useSingleEntry(id);
  const version = entry ? `${entry.mtimeMs}-${entry.size}` : "";
  const { details, loading, error } = useImageDetails(id, version);
  // 顺带记下是不是动图：顶栏的“编辑”按钮据此置灰
  const animated = details?.animated;
  useEffect(() => {
    if (animated !== undefined) noteAnimated(id, animated);
  }, [id, animated]);
  const yesNo = (b: boolean) => t(b ? "details.yes" : "details.no");
  const modified = details ? formatModified(details.mtimeMs) : null;
  const color = details ? colorText(details) : null;
  const full = useAnnotFull(id, useInLibrary(id));

  return (
    <aside className="details-panel" aria-label={t("details.title")}>
      <AnnotGroup id={id} full={full} />
      <SourceGroup id={id} source={full?.source ?? null} />
      <ColorsGroup id={id} />
      <AiGroup id={id} ai={details?.ai} />
      <Group title={t("details.group.file")}>
        {entry && <Row label={t("details.name")}>{entry.name}</Row>}
        {details && (
          <Row label={t("details.path")} selectable>
            {details.path}
          </Row>
        )}
        {entry && <Row label={t("details.size")}>{formatBytes(entry.size)}</Row>}
        {modified && <Row label={t("details.modified")}>{modified}</Row>}
      </Group>
      <Group title={t("details.group.image")}>
        {entry && hasSize(entry) && (
          <Row label={t("details.dimensions")}>
            {`${entry.width} × ${entry.height}${details?.vector ? ` · ${t("details.vector")}` : ""}`}
          </Row>
        )}
        {color && !details?.vector && <Row label={t("details.color")}>{color}</Row>}
        {details?.hasAlpha != null && <Row label={t("details.alpha")}>{yesNo(details.hasAlpha)}</Row>}
        {details?.dpi && !details.vector && <Row label={t("details.dpi")}>{dpiText(details.dpi)}</Row>}
        {details?.animated && <Row label={t("details.animated")}>{yesNo(true)}</Row>}
      </Group>
      {details && details.exif.length > 0 && (
        <Group title={t("details.group.exif")}>
          {details.exif.map((e) => (
            <Row key={e.key} label={t(`details.exif.${e.key}` as MessageKey)}>
              {e.value}
            </Row>
          ))}
        </Group>
      )}
      {details?.gps && (
        <Group title={t("details.group.gps")}>
          <Row label={t("details.gps.coords")} selectable>
            {details.gps.coords}
          </Row>
          {details.gps.altitude !== null && <Row label={t("details.gps.altitude")}>{details.gps.altitude}</Row>}
          <div className="details-actions">
            <button type="button" className="details-btn" onClick={() => void copyCoords(id)}>
              {t("details.gps.copy")}
            </button>
            {IS_MAC && (
              <button type="button" className="details-btn" onClick={() => void showInMaps(id)}>
                {t("details.gps.openMaps")}
              </button>
            )}
          </div>
        </Group>
      )}
      {error && <div className="details-error">{t("details.error")}</div>}
      {loading && <div className="details-loading">{t("details.loading")}</div>}
    </aside>
  );
}
