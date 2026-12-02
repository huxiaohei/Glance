import { useEffect, useState } from "react";
import { applyColorHex } from "../../app/searchActions";
import { searchFeatures } from "../../ipc/api";
import { t } from "../../i18n";
import type { FeatureInfo, FileId } from "../../ipc/types";
import { defaultScope } from "../../lib/searchQuery";
import { useCatalog } from "../../stores/catalog";
import { useLibrary } from "../../stores/library";
import { useNav } from "../../stores/nav";

/** 这张图索引里的主色；还没有特征时 null。迟到的上一张的结果按 id 丢弃。 */
function useFeatures(id: FileId): FeatureInfo | null {
  const [got, setGot] = useState<{ id: FileId; f: FeatureInfo | null } | null>(null);
  useEffect(() => {
    let live = true;
    Promise.resolve()
      .then(() => searchFeatures(id))
      .then((f) => live && setGot({ id, f: f ?? null }))
      .catch(() => live && setGot({ id, f: null }));
    return () => {
      live = false;
    };
  }, [id]);
  return got?.id === id ? got.f : null;
}

const percent = (share: number) => `${Math.round(share * 100)}%`;

/**
 * “主色”组：比例条（每段宽按占比）与百分比。点色块以该色按颜色搜索并回到网格；没有特征时整组不出现。
 * 色块是被显示的颜色本身，不属于界面主题。
 */
export default function ColorsGroup({ id }: { id: FileId }) {
  const f = useFeatures(id);
  if (!f || f.colors.length === 0) return null;
  const search = (hex: string) => {
    const scope = defaultScope(useCatalog.getState().root, useLibrary.getState().rootLibs);
    useNav.getState().reset();
    applyColorHex(hex, scope);
  };
  return (
    <section className="details-group">
      <h3 className="details-title details-title-row">
        <span>{t("details.group.colors")}</span>
        <span className="details-title-aside">{t("details.colors.hint")}</span>
      </h3>
      <div className="color-bar">
        {f.colors.map((c) => (
          <button
            key={c.hex}
            type="button"
            className="color-seg"
            style={{ background: c.hex, flexGrow: c.share }}
            aria-label={t("details.colors.search", { hex: c.hex })}
            title={`${c.hex} · ${percent(c.share)}`}
            onClick={() => search(c.hex)}
          />
        ))}
      </div>
      <div className="color-pcts">
        {f.colors.map((c) => (
          <span key={c.hex} className="color-pct" style={{ flexGrow: c.share }}>
            {percent(c.share)}
          </span>
        ))}
      </div>
    </section>
  );
}
