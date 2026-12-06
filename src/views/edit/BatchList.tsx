import { useEffect, useRef, type MouseEvent } from "react";
import { batchGoto } from "../../app/batchMode";
import { skipReasonText } from "../../app/batchToast";
import { t } from "../../i18n";
import { formatBytes } from "../../lib/formatBytes";
import { useCatalog } from "../../stores/catalog";
import { useEditUi } from "../../stores/editUi";
import { useNav } from "../../stores/nav";

const keepFocus = (e: MouseEvent) => e.preventDefault();

/**
 * 批量模式的处理清单：选中的图按网格顺序一张一行，文件名与原大小；跳过的图变暗并写明原因（清单未到时不标）。
 * 当前预览的那张高亮并保持可见，点一行切到那张。放不下时在清单里上下滚动。
 */
export default function BatchList() {
  const ids = useEditUi((s) => s.batch?.ids ?? null);
  const plan = useEditUi((s) => s.batch?.plan ?? null);
  const entries = useCatalog((s) => s.entries);
  const current = useNav((s) => {
    const top = s.stack[s.stack.length - 1];
    return top.kind === "single" ? top.id : null;
  });
  const listRef = useRef<HTMLUListElement>(null);

  // 当前这张换了（方向键、滚轮、缩略图条）：滚到可见
  useEffect(() => {
    const el = listRef.current?.querySelector<HTMLElement>("[aria-current=true]");
    el?.scrollIntoView?.({ block: "nearest" });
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
          const isCurrent = id === current;
          return (
            <li key={id}>
              <button
                type="button"
                className={`edit-batch-item${skip ? " is-skipped" : ""}`}
                aria-current={isCurrent ? true : undefined}
                title={name}
                onMouseDown={keepFocus}
                onClick={() => batchGoto(id)}
              >
                <span className="edit-batch-name">{name}</span>
                <span className="edit-batch-meta">
                  {skip ? skipReasonText(skip.reason) : entry ? formatBytes(entry.size) : ""}
                </span>
              </button>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
