import { useEffect, useRef, type MouseEvent } from "react";
import { batchGoto } from "../../app/batchMode";
import { skipReasonText } from "../../app/batchToast";
import { t } from "../../i18n";
import type { FileId } from "../../ipc/types";
import { formatBytes } from "../../lib/formatBytes";
import { estimateTotals, startEstimate, stopEstimate, useBatchEstimate } from "../../stores/batchEstimate";
import { useCatalog } from "../../stores/catalog";
import { currentParams, useEditUi } from "../../stores/editUi";
import { useNav } from "../../stores/nav";
import { sizeDelta } from "./SizeFooter";

const keepFocus = (e: MouseEvent) => e.preventDefault();

/** 参数变了之后等这么久再重算预估（拖滑块时不每一步都算）。 */
export const ESTIMATE_DELAY_MS = 400;

function useCurrentId(): FileId | null {
  return useNav((s) => {
    const top = s.stack[s.stack.length - 1];
    return top.kind === "single" ? top.id : null;
  });
}

/** 清单到了、或参数变了（防抖）时按当前参数重算整批的预估；当前这张排最前。卸下（退出批量）时停止。 */
function useEstimates(current: FileId | null): void {
  const plan = useEditUi((s) => s.batch?.plan ?? null);
  const paramsKey = useEditUi((s) => (s.batch ? JSON.stringify(currentParams(s)) : ""));
  const currentRef = useRef(current);
  currentRef.current = current;

  useEffect(() => {
    if (plan === null) return;
    const timer = setTimeout(() => {
      const cur = currentRef.current;
      const ids = plan.process;
      const order = cur !== null && ids.includes(cur) ? [cur, ...ids.filter((x) => x !== cur)] : ids;
      startEstimate(order, currentParams(useEditUi.getState()));
    }, ESTIMATE_DELAY_MS);
    return () => clearTimeout(timer);
  }, [plan, paramsKey]);

  useEffect(() => () => stopEstimate(), []);
}

/**
 * 批量模式的处理清单：选中的图按网格顺序一张一行。第一行文件名（右侧节省或变大的比例），
 * 第二行“原大小 → 预估大小”（还在算时“计算中…”）；跳过的图变暗并写明原因（清单未到时不标）。
 * 当前预览的那张高亮并保持可见，点一行切到那张。放不下时在清单里上下滚动。
 */
export default function BatchList() {
  const ids = useEditUi((s) => s.batch?.ids ?? null);
  const plan = useEditUi((s) => s.batch?.plan ?? null);
  const compress = useEditUi((s) => s.tab === "compress");
  const entries = useCatalog((s) => s.entries);
  const sizes = useBatchEstimate((s) => s.sizes);
  const current = useCurrentId();
  const listRef = useRef<HTMLUListElement>(null);
  useEstimates(current);

  // 当前这张换了（方向键、滚轮、缩略图条）：只滚清单自己，让它可见（scrollIntoView 会连带滚动外层）
  useEffect(() => {
    const list = listRef.current;
    const el = list?.querySelector<HTMLElement>("[aria-current=true]");
    if (!list || !el) return;
    const top = el.offsetTop - list.offsetTop;
    if (top < list.scrollTop) list.scrollTop = top;
    else if (top + el.offsetHeight > list.scrollTop + list.clientHeight) {
      list.scrollTop = top + el.offsetHeight - list.clientHeight;
    }
  }, [current]);

  if (ids === null) return null;
  const skipped = new Map(plan?.skipped.map((k) => [k.id, k]) ?? []);

  return (
    <section className="edit-batch">
      <div className="edit-batch-head">
        <span className="edit-batch-title">{t("edit.batch.list")}</span>
        {plan && (
          <span className="edit-batch-counts">
            {t("edit.batch.counts", { n: plan.process.length, m: plan.skipped.length })}
          </span>
        )}
      </div>
      <ul className="edit-batch-list" ref={listRef}>
        {ids.map((id) => {
          const entry = entries.get(id);
          const skip = skipped.get(id);
          const name = entry?.name ?? skip?.name ?? "";
          const src = entry ? formatBytes(entry.size) : "";
          let meta = src;
          let delta: { text: string; larger: boolean } | null = null;
          if (skip) {
            meta = skipReasonText(skip.reason);
          } else if (plan && entry) {
            const out = sizes.get(id);
            const text = !sizes.has(id) ? t("edit.size.computing") : out == null ? "—" : formatBytes(out);
            meta = `${src} → ${text}`;
            if (out != null) delta = sizeDelta(entry.size, out, compress);
          }
          return (
            <li key={id}>
              <button
                type="button"
                className={`edit-batch-item${skip ? " is-skipped" : ""}${delta?.larger ? " is-larger" : ""}`}
                aria-current={id === current ? true : undefined}
                title={name}
                onMouseDown={keepFocus}
                onClick={() => batchGoto(id)}
              >
                <span className="edit-batch-line">
                  <span className="edit-batch-name">{name}</span>
                  {delta && <span className="edit-batch-delta">{delta.text}</span>}
                </span>
                <span className="edit-batch-meta">{meta}</span>
              </button>
            </li>
          );
        })}
      </ul>
    </section>
  );
}

/** 批量模式底部的合计：处理清单里已算出的图“原大小之和 → 预估大小之和”，没算完时结果侧写“计算中 n / N”。 */
export function BatchTotal() {
  const plan = useEditUi((s) => s.batch?.plan ?? null);
  const compress = useEditUi((s) => s.tab === "compress");
  const entries = useCatalog((s) => s.entries);
  const sizes = useBatchEstimate((s) => s.sizes);
  if (plan === null || plan.process.length === 0) return <div className="edit-size edit-batch-total" />;
  const ids = plan.process;
  const srcAll = ids.reduce((n, id) => n + (entries.get(id)?.size ?? 0), 0);
  const tot = estimateTotals(ids, sizes, (id) => entries.get(id)?.size ?? 0);
  const finished = tot.done === ids.length;
  // 有算不出的图时合计只比较算出的那些，免得把它们当成 0 字节
  const delta = finished && tot.out > 0 ? sizeDelta(tot.src, tot.out, compress) : null;
  const out = finished
    ? tot.out > 0 || tot.failed === 0 ? formatBytes(tot.out) : "—"
    : t("edit.batch.estimating", { done: tot.done, n: ids.length });
  return (
    <div className={`edit-size edit-batch-total${delta?.larger ? " is-larger" : ""}`}>
      <span className="edit-size-src">{t("edit.batch.total", { size: formatBytes(finished && tot.failed > 0 ? tot.src : srcAll) })}</span>
      <span className="edit-size-arrow" aria-hidden="true">→</span>
      <span className="edit-size-out">{out}</span>
      {delta && <span className="edit-size-delta">{delta.text}</span>}
    </div>
  );
}
