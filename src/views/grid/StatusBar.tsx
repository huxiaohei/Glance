import { useMemo } from "react";
import { allCommands } from "../../app/commands";
import { pickAndTransfer, trashTargets } from "../../app/fileOps";
import { IS_MAC, formatKey } from "../../app/keys";
import { t } from "../../i18n";
import { useBasket } from "../../stores/basket";
import { useBatch } from "../../stores/batch";
import { useCatalog } from "../../stores/catalog";
import { allNoCompressNames } from "../../lib/editAvailability";
import { gridHints } from "../../lib/keyHints";
import { useSearch } from "../../stores/search";
import { searchCounts } from "../../lib/searchStatus";
import { useSelection } from "../../stores/selection";
import { unavailableTip } from "../../lib/unavailableTip";
import { allUnavailable, useThumbs } from "../../stores/thumbs";
import { useSettings } from "../../stores/settings";
import KeyHints from "../common/KeyHints";
import { libraryOf } from "../../lib/libraryScope";
import { useLibrary } from "../../stores/library";

/** 删除按钮的悬停提示：命令名加它的第一个快捷键（取自命令表）。 */
function deleteTitle(): string {
  const cmd = allCommands().find((c) => c.id === "file.trash");
  if (!cmd || cmd.keys.length === 0) return t("status.delete");
  return `${t(cmd.title)} (${formatKey(cmd.keys[0], IS_MAC)})`;
}

/** 移动按钮的悬停提示：取自命令表里 file.moveTo 的标题（没有快捷键）。 */
function moveTitle(): string {
  const cmd = allCommands().find((c) => c.id === "file.moveTo");
  return cmd ? t(cmd.title) : t("status.move");
}

/** 批量按钮：直接执行命令表里的命令；批量进行中禁用；blocked 不为空时禁用并以它为说明（选中的图都不能这样处理）。 */
function BatchButton({ id, label, busy, blocked = null }: { id: string; label: string; busy: boolean; blocked?: string | null }) {
  const cmd = allCommands().find((c) => c.id === id);
  if (!cmd) return null;
  return (
    <button
      type="button"
      className="status-action"
      disabled={busy || blocked !== null}
      title={busy ? t("batch.running") : blocked ?? t(cmd.title)}
      onClick={() => cmd.run({ shift: false, repeat: false })}
    >
      {label}
    </button>
  );
}

/** 选中的图全是不能压缩的格式（GIF / BMP / HEIC / HEIF / AVIF / SVG / TGA / TIFF / PSD）：“压缩”按钮置灰（混选时由后端跳过）。 */
function useNoneCompressible(): boolean {
  const ids = useSelection((s) => s.ids);
  const entries = useCatalog((s) => s.entries);
  return useMemo(() => allNoCompressNames([...ids].map((id) => entries.get(id)?.name ?? "")), [ids, entries]);
}

/** 选中的图全都不能显示（缺系统解码组件或没有预览图）：压缩、转格式都置灰；返回说明文字，否则 null。 */
function useUnavailableTip(): string | null {
  const ids = useSelection((s) => s.ids);
  const unavailable = useThumbs((s) => s.unavailable);
  return useMemo(() => (allUnavailable(unavailable, ids) ? unavailableTip(unavailable, ids) : null), [ids, unavailable]);
}

/** 选中的图里有几张还不在对比篮里。 */
function useSelectedNotInBasket(): number {
  const ids = useSelection((s) => s.ids);
  const order = useBasket((s) => s.order);
  return useMemo(() => {
    if (ids.size === 0) return 0;
    const inBasket = new Set(order);
    let n = 0;
    for (const id of ids) if (!inBasket.has(id)) n++;
    return n;
  }, [ids, order]);
}

/** 选中的图里有没有在素材库里的（有则提示 T 加标签）。 */
function useSelectedInLibrary(): boolean {
  const ids = useSelection((s) => s.ids);
  const entries = useCatalog((s) => s.entries);
  const rootLibs = useLibrary((s) => s.rootLibs);
  return useMemo(() => {
    if (rootLibs.length === 0) return false;
    for (const id of ids) {
      const e = entries.get(id);
      if (e && libraryOf(e.relPath, rootLibs) !== null) return true;
    }
    return false;
  }, [ids, entries, rootLibs]);
}

/** libs：搜索结果涉及的素材库数（由 GridView 按当前列表算）。 */
export default function StatusBar({ total, libs = 0 }: { total: number; libs?: number }) {
  const watchFailed = useCatalog((s) => s.watchFailed);
  const selected = useSelection((s) => s.ids.size);
  const inBasket = useBasket((s) => s.order.length);
  const showHints = useSettings((s) => s.settings.showKeyHints);
  const notInBasket = useSelectedNotInBasket();
  const busy = useBatch((s) => s.progress !== null);
  const noneCompressible = useNoneCompressible();
  const codecTip = useUnavailableTip();
  const selectedInLibrary = useSelectedInLibrary();
  const searching = useSearch((s) => s.active || s.mode !== "idle");
  const pending = useSearch((s) => searchCounts(s).pending);
  const offline = useSearch((s) => searchCounts(s).offline);
  const progress = useSearch((s) => s.progress);
  const dup = useSearch((s) => s.dup && s.mode === "session");
  const sep = <span aria-hidden="true">{t("status.sep")}</span>;
  return (
    <div className="status-bar">
      <span className="status-counts">
        {searching ? <span>{t("search.status.found", { n: total })}</span> : <span>{t("grid.total", { n: total })}</span>}
        {searching && libs > 0 && sep}
        {searching && libs > 0 && <span>{t("search.status.inLibs", { n: libs })}</span>}
        {searching && pending > 0 && sep}
        {searching && pending > 0 && <span>{t("search.status.pending", { n: pending })}</span>}
        {searching && offline > 0 && sep}
        {searching && offline > 0 && <span>{t("search.status.offline", { n: offline })}</span>}
        {selected > 0 && <span aria-hidden="true">{t("status.sep")}</span>}
        {selected > 0 && <span>{t("status.selected", { n: selected })}</span>}
        {inBasket > 0 && <span aria-hidden="true">{t("status.sep")}</span>}
        {inBasket > 0 && <span>{t("basket.status", { n: inBasket })}</span>}
      </span>
      {!searching && progress && (
        <span role="status">
          {t("search.status.indexing", { done: progress.done.toLocaleString(), total: progress.total.toLocaleString() })}
        </span>
      )}
      {watchFailed && <span className="status-warn">{t("status.watchFailed")}</span>}
      {showHints && <KeyHints hints={gridHints({ selected, selectedNotInBasket: notInBasket, basket: inBasket, selectedInLibrary, searching, canSearch: true })} />}
      {selected > 0 && <BatchButton id="grid.batchCompress" label={t("status.compress")} busy={busy} blocked={codecTip ?? (noneCompressible ? t("edit.compress.unsupported") : null)} />}
      {selected > 0 && <BatchButton id="grid.batchConvert" label={t("status.convert")} busy={busy} blocked={codecTip} />}
      {selected > 0 && (
        <button type="button" className="status-action" title={moveTitle()} onClick={() => void pickAndTransfer("move")}>
          {t("status.move")}
        </button>
      )}
      {selected > 0 && !dup && (
        <button type="button" className="status-action" title={deleteTitle()} onClick={() => void trashTargets()}>
          {t("status.delete")}
        </button>
      )}
      {/* 查重结果：勾选就是选中，一键移到废纸篓（一步撤销） */}
      {selected > 0 && dup && (
        <button type="button" className="status-action status-dup-trash" onClick={() => void trashTargets()}>
          {t("dup.trash", { n: selected })}
        </button>
      )}
    </div>
  );
}
