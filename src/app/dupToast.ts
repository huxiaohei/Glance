import { t } from "../i18n";
import { useSearch } from "../stores/search";
import { dismissToast, showToast, updateToast, type ToastSpec } from "../stores/toast";
import { cancelDupRun } from "./dupRun";

/** 查重开始这么久还没结束，才出现进度形态的提示条。 */
const PROGRESS_DELAY_MS = 500;

/** 查重的进度提示条（做法同批量压缩）：500 ms 后出现，带“取消”；stop() 收起。 */
export function startDupToast(): { stop(): void } {
  let key: number | null = null;
  let over = false;
  const spec = (): ToastSpec => {
    const p = useSearch.getState().dupProgress;
    return {
      text: p && p.total > 0 ? t("dup.progress", { done: p.done.toLocaleString(), total: p.total.toLocaleString() }) : t("dup.progressStart"),
      ...(p && p.total > 0 ? { progress: { done: p.done, total: p.total } } : {}),
      busy: true,
      actions: [{ label: t("dup.cancel"), run: cancelDupRun, keep: true }],
    };
  };
  const render = () => {
    if (key !== null && updateToast(key, spec())) return;
    key = showToast(spec());
  };
  const timer = setTimeout(() => {
    if (!over) render();
  }, PROGRESS_DELAY_MS);
  const off = useSearch.subscribe((s, prev) => {
    if (s.dupProgress !== prev.dupProgress && key !== null && !over) render();
  });
  return {
    stop() {
      over = true;
      clearTimeout(timer);
      off();
      if (key !== null) dismissToast(key);
    },
  };
}
