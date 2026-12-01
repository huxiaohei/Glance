import { sanitizeTags } from "../shared/tags";
import type { Candidate } from "../shared/pageImages";
import type { Target } from "../shared/targets";

const msg = (k: string, s?: string | string[]) => chrome.i18n.getMessage(k, s);
const open = new WeakMap<ShadowRoot, () => void>();

export interface DialogCtx {
  targets: Target[];
  tags: string[];
  /** 目标的显示名；缺省时收集箱显示固定文字，其余显示相对目录。 */
  label?: (t: Target) => string;
  onCollect(items: Candidate[], t: Target, tags: string[]): Promise<void>;
}

const el = <K extends keyof HTMLElementTagNameMap>(tag: K, cls = "", text = "") => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text) e.textContent = text;
  return e;
};

/** 收集本页图片弹层（草图 05）。点“收进”后立刻关闭，进度由后台经提示条给出。 */
export function openCollectDialog(root: ShadowRoot, found: { items: Candidate[]; skipped: number }, ctx: DialogCtx): void {
  const candidates = found.items;
  const skipped = found.skipped;
  open.get(root)?.();
  const label = ctx.label ?? ((t: Target) => (t.lib === null ? msg("dialog_inbox") : t.rel || t.lib));

  const backdrop = el("div", "backdrop");
  const panel = el("div", "panel collect");
  panel.setAttribute("role", "dialog");
  backdrop.append(panel);

  const selected = new Set<string>();
  let bySize = false;
  let target: Target = ctx.targets[0] ?? { lib: null, rel: "" };
  let tags = sanitizeTags(ctx.tags);

  // 头
  const head = el("div", "c-head");
  const title = el("b", "", msg("dialog_title"));
  const sub = el(
    "span",
    "c-sub",
    skipped > 0 ? msg("dialog_foundSkipped", [String(candidates.length), String(skipped)]) : msg("dialog_found", String(candidates.length)),
  );
  const allBtn = el("button", "", msg("dialog_selectAll"));
  allBtn.dataset.action = "all";
  const sortBtn = el("button", "", msg("dialog_sortSize"));
  sortBtn.dataset.action = "sort";
  sortBtn.setAttribute("aria-pressed", "false");
  const spacer = el("span", "spacer");
  head.append(title, sub, spacer, sortBtn, allBtn);

  // 网格
  const grid = el("div", "c-grid");
  const area = (c: Candidate) => c.w * c.h;
  const cardOf = new Map<string, HTMLButtonElement>();
  for (const c of candidates) {
    const b = el("button", "c-card");
    b.dataset.card = c.src;
    b.setAttribute("aria-pressed", "false");
    const im = el("img");
    im.src = c.src;
    im.alt = "";
    im.loading = "lazy";
    im.decoding = "async";
    b.append(im);
    if (c.w > 0 && c.h > 0) b.append(el("span", "c-size", `${c.w}×${c.h}`));
    b.append(el("span", "c-tick"));
    b.addEventListener("click", () => {
      if (!selected.delete(c.src)) selected.add(c.src);
      sync();
    });
    cardOf.set(c.src, b);
  }
  const layout = () => {
    const order = bySize ? [...candidates].sort((a, b) => area(b) - area(a)) : candidates;
    grid.replaceChildren(...order.map((c) => cardOf.get(c.src)!));
  };

  // 脚
  const foot = el("div", "c-foot");
  const into = el("span", "c-sub", msg("dialog_into"));
  const select = el("select", "c-target");
  select.dataset.field = "target";
  ctx.targets.forEach((t, i) => {
    const o = el("option", "", label(t));
    o.value = String(i);
    select.append(o);
  });
  select.addEventListener("change", () => {
    target = ctx.targets[Number(select.value)] ?? target;
  });
  const tagBox = el("span", "c-tags");
  const tagInput = el("input", "c-taginput");
  tagInput.dataset.field = "tag";
  tagInput.placeholder = msg("dialog_tagPlaceholder");
  const renderTags = () => {
    tagBox.replaceChildren(
      ...tags.map((t) => {
        const chip = el("span", "c-chip", t);
        chip.dataset.tag = t;
        const x = el("button", "c-x", "✕");
        x.dataset.action = "untag";
        x.setAttribute("aria-label", msg("dialog_tagRemove"));
        x.addEventListener("click", () => {
          tags = tags.filter((y) => y !== t);
          renderTags();
        });
        chip.append(x);
        return chip;
      }),
      tagInput,
    );
  };
  tagInput.addEventListener("keydown", (e) => {
    if (e.key !== "Enter") return;
    e.preventDefault();
    e.stopPropagation();
    const v = tagInput.value.trim();
    tags = sanitizeTags([...tags, v]);
    tagInput.value = "";
    renderTags();
    tagInput.focus();
  });
  const cancel = el("button", "", msg("dialog_cancel"));
  cancel.dataset.action = "cancel";
  const go = el("button", "primary");
  go.dataset.action = "collect";
  foot.append(into, select, tagBox, el("span", "spacer"), cancel, go);

  function sync() {
    for (const [src, b] of cardOf) b.setAttribute("aria-pressed", selected.has(src) ? "true" : "false");
    go.textContent = msg("dialog_collect", String(selected.size));
    go.disabled = selected.size === 0;
    const allOn = selected.size === candidates.length && candidates.length > 0;
    allBtn.textContent = msg(allOn ? "dialog_selectNone" : "dialog_selectAll");
  }

  let done = false;
  const close = () => {
    if (done) return;
    done = true;
    if (open.get(root) === close) open.delete(root);
    document.removeEventListener("keydown", onKey, true);
    backdrop.remove();
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Escape") {
      e.stopPropagation();
      close();
    }
  };

  allBtn.addEventListener("click", () => {
    if (selected.size === candidates.length) selected.clear();
    else candidates.forEach((c) => selected.add(c.src));
    sync();
  });
  sortBtn.addEventListener("click", () => {
    bySize = !bySize;
    sortBtn.setAttribute("aria-pressed", String(bySize));
    layout();
  });
  cancel.addEventListener("click", close);
  go.addEventListener("click", () => {
    if (selected.size === 0) return;
    const items = candidates.filter((c) => selected.has(c.src));
    const t = target;
    const tg = sanitizeTags(tags);
    close();
    void ctx.onCollect(items, t, tg).catch(() => undefined);
  });
  backdrop.addEventListener("mousedown", (e) => {
    if (e.target === backdrop) close();
  });

  panel.append(head, grid, foot);
  open.set(root, close);
  document.addEventListener("keydown", onKey, true);
  layout();
  renderTags();
  sync();
  root.append(backdrop);
}
