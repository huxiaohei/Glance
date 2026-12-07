import { hasPanel, type Hello, type TreeList } from "../shared/proto";
import type { Target } from "../shared/targets";
import { imageSrc } from "./dropZone";
import { defaultLib, edgeDir, visibleRows } from "./panelModel";

export interface PanelDeps {
  state(): Promise<{ hello: Hello | null; recent: Target[] }>;
  /** 经 TreeCache；失败、无应答一律当 null。 */
  tree(lib: string): Promise<TreeList | null>;
  label(t: Target): string;
  /** 打开选择框（停在这个库）；取消返回 null。 */
  pick(hello: Hello, lib: string): Promise<Target | null>;
  enabled(): Promise<boolean>;
}

const msg = (k: string, s?: string) => chrome.i18n.getMessage(k, s);
const TAB_MS = 500;
const EXPAND_MS = 600;
const SCROLL_STEP = 8;
const SCROLL_TICK_MS = 16;
const SCROLL_STALE_MS = 200;
const RECENT_MAX = 3;

const el = (doc: Document, tag: string, cls?: string): HTMLElement => {
  const e = doc.createElement(tag);
  if (cls) e.className = cls;
  return e;
};

/**
 * 拖图片时在视口上方居中弹出收图面板（协议 ≥ 2）；协议 1 的旧 Glance 退回 `opts.legacy`（原投放区）。
 * 松在某个落点上调用 `onDrop`；`dragend`、Esc、指针离开窗口、投放后收起。面板以外的松手不拦截。
 * 返回卸载函数。
 */
export function installDropPanel(
  doc: Document,
  root: ShadowRoot | (() => ShadowRoot),
  deps: PanelDeps,
  onDrop: (src: string, t: Target) => void,
  opts: { allowUntrusted?: boolean; legacy?: () => (() => void) & { show(src: string): void } } = {},
): () => void {
  let panel: HTMLElement | null = null;
  let seq = 0;
  let treeSeq = 0;
  let legacyZone: (((() => void) & { show(src: string): void })) | null = null;
  const stopLegacy = () => {
    legacyZone?.();
    legacyZone = null;
  };
  let timers: { tab?: ReturnType<typeof setTimeout>; expand?: ReturnType<typeof setTimeout>; scroll?: ReturnType<typeof setInterval> } = {};
  let hoverKey: string | null = null;

  // 面板的当前状态
  let src = "";
  let hello: Hello | null = null;
  let recent: Target[] = [];
  let curLib = "";
  let tree: TreeList = { dirs: [], truncated: false };
  let expanded = new Set<string>();
  let list: HTMLElement | null = null;
  let tabsEl: HTMLElement | null = null;
  let overEl: HTMLElement | null = null;
  let scrollDir: -1 | 0 | 1 = 0;
  let lastOver = 0;

  const clearTimers = () => {
    clearTimeout(timers.tab);
    clearTimeout(timers.expand);
    clearInterval(timers.scroll);
    timers = {};
    hoverKey = null;
    scrollDir = 0;
  };
  const hide = () => {
    seq++;
    treeSeq++;
    clearTimers();
    panel?.remove();
    panel = null;
    list = null;
    tabsEl = null;
    overEl = null;
  };

  const online = () => (hello ? hello.libs.filter((l) => !l.offline) : []);

  const render = () => {
    if (!panel || !hello || !list) return;
    if (tabsEl) {
      tabsEl.replaceChildren();
      for (const l of online()) {
        const b = el(doc, "button", "tab");
        b.dataset.lib = l.uid;
        b.setAttribute("aria-selected", String(l.uid === curLib));
        b.textContent = l.name;
        tabsEl.append(b);
      }
    }
    const nodes: HTMLElement[] = [];
    const recents = recent
      .slice(0, RECENT_MAX)
      .map((t, i) => ({ t, i, text: deps.label(t) }))
      .filter((r) => r.text !== "");
    if (recents.length > 0) {
      const head = el(doc, "div", "heading");
      head.textContent = msg("panel_recent");
      nodes.push(head);
      for (const r of recents) {
        const row = el(doc, "div", "row");
        row.dataset.recent = String(r.i);
        row.textContent = r.text;
        nodes.push(row);
      }
    }
    const head = el(doc, "div", "heading");
    head.textContent = msg("panel_all");
    nodes.push(head);
    for (const r of visibleRows(tree.dirs, expanded)) {
      const row = el(doc, "div", "row");
      row.dataset.rel = r.rel;
      row.style.paddingLeft = `${r.depth * 16}px`;
      if (r.hasKids) row.dataset.kids = r.open ? "open" : "closed";
      const mark = el(doc, "span", "mark");
      mark.textContent = r.hasKids ? (r.open ? "▾" : "▸") : "";
      const name = el(doc, "span");
      name.textContent = r.name;
      row.append(mark, name);
      nodes.push(row);
    }
    if (tree.truncated) {
      const t = el(doc, "div", "truncated");
      t.dataset.truncated = "";
      t.textContent = msg("panel_truncated");
      nodes.push(t);
    }
    list.replaceChildren(...nodes);
    overEl = null;
  };

  const loadTree = async (lib: string) => {
    const my = ++treeSeq;
    let t: TreeList | null = null;
    try {
      t = (await deps.tree(lib)) ?? null;
    } catch {
      t = null;
    }
    if (my !== treeSeq || !panel) return;
    tree = t ?? { dirs: [], truncated: false };
    render();
  };

  const switchLib = (uid: string) => {
    if (uid === curLib) return;
    curLib = uid;
    expanded = new Set();
    tree = { dirs: [], truncated: false };
    render();
    void loadTree(uid);
  };

  const setOver = (next: HTMLElement | null) => {
    if (overEl === next) return;
    overEl?.classList.remove("over");
    overEl = next;
    overEl?.classList.add("over");
  };

  const targetOf = (from: EventTarget | null): { kind: string; el: HTMLElement } | null => {
    if (!(from instanceof Element)) return null;
    for (const kind of ["inbox", "recent", "rel", "more", "lib"]) {
      const sel = kind === "inbox" ? "[data-inbox]" : `[data-${kind}]`;
      const e = from.closest(sel);
      if (e instanceof HTMLElement && panel?.contains(e)) return { kind, el: e };
    }
    return null;
  };
  const droppable = (t: { kind: string; el: HTMLElement } | null) =>
    t !== null && t.kind !== "lib" && !(t.kind === "inbox" && t.el.getAttribute("aria-disabled") === "true");

  const scrollTick = () => {
    if (!list || scrollDir === 0 || Date.now() - lastOver > SCROLL_STALE_MS) {
      clearInterval(timers.scroll);
      timers.scroll = undefined;
      return;
    }
    list.scrollTop += scrollDir * SCROLL_STEP;
  };

  const onPanelOver = (e: Event) => {
    const d = e as DragEvent;
    d.preventDefault(); // 面板上松手一律由我们处理，免得页面跳到图片地址
    const t = targetOf(d.target);
    setOver(droppable(t) || t?.kind === "lib" ? t!.el : null);

    // 悬停：页签切库、收起的文件夹展开
    const key = t && (t.kind === "lib" || (t.kind === "rel" && t.el.dataset.kids === "closed")) ? `${t.kind}:${t.el.dataset.lib ?? t.el.dataset.rel}` : null;
    if (key !== hoverKey) {
      clearTimeout(timers.tab);
      clearTimeout(timers.expand);
      hoverKey = key;
      if (t && key) {
        if (t.kind === "lib") {
          const uid = t.el.dataset.lib!;
          if (uid !== curLib) timers.tab = setTimeout(() => switchLib(uid), TAB_MS);
        } else {
          const rel = t.el.dataset.rel!;
          timers.expand = setTimeout(() => {
            expanded.add(rel);
            render();
          }, EXPAND_MS);
        }
      }
    }

    // 列表上下边缘自动滚动
    if (list && list.contains(d.target as Node)) {
      scrollDir = edgeDir(d.clientY, list.getBoundingClientRect());
      lastOver = Date.now();
      if (scrollDir !== 0 && timers.scroll === undefined) timers.scroll = setInterval(scrollTick, SCROLL_TICK_MS);
    } else {
      scrollDir = 0;
    }
  };

  const onPanelLeave = (e: Event) => {
    const d = e as DragEvent;
    const to = d.relatedTarget;
    if (to instanceof Node && panel?.contains(to)) {
      const from = targetOf(d.target);
      const into = targetOf(to);
      if (from?.el === into?.el) return;
    }
    setOver(null);
    clearTimeout(timers.tab);
    clearTimeout(timers.expand);
    hoverKey = null;
    scrollDir = 0;
  };

  const onPanelDrop = (e: Event) => {
    e.preventDefault();
    e.stopPropagation();
    const t = targetOf(e.target);
    const h = hello;
    const s = src;
    const lib = curLib;
    const rec = t?.kind === "recent" ? recent[Number(t.el.dataset.recent)] : undefined;
    hide();
    if (!t || !h || !droppable(t)) return;
    switch (t.kind) {
      case "inbox":
        onDrop(s, { lib: null, rel: "" });
        break;
      case "recent":
        if (rec) onDrop(s, rec);
        break;
      case "rel":
        onDrop(s, { lib, rel: t.el.dataset.rel! });
        break;
      case "more":
        void deps
          .pick(h, lib)
          .catch(() => null)
          .then((picked) => {
            if (picked) onDrop(s, picked);
          });
        break;
    }
  };

  const build = (): HTMLElement => {
    const h = hello!;
    const p = el(doc, "div", "panel drop-panel");
    const inbox = el(doc, "div", "inbox");
    inbox.dataset.inbox = "";
    if (h.default === undefined) {
      inbox.setAttribute("aria-disabled", "true");
      inbox.textContent = msg("panel_noDefault");
    } else {
      inbox.textContent = msg("panel_inbox", deps.label({ lib: null, rel: "" }));
    }
    const right = el(doc, "div", "right");
    if (online().length > 1) {
      tabsEl = el(doc, "div", "tabs");
      right.append(tabsEl);
    }
    list = el(doc, "div", "list");
    list.dataset.list = "";
    const more = el(doc, "button", "more");
    more.dataset.more = "";
    more.textContent = msg("panel_more");
    right.append(list, more);
    p.append(inbox, right);
    p.addEventListener("dragover", onPanelOver);
    p.addEventListener("dragleave", onPanelLeave);
    p.addEventListener("drop", onPanelDrop);
    return p;
  };

  const show = async (from: string) => {
    const my = ++seq;
    try {
      if (!(await deps.enabled())) return;
      const s = await deps.state();
      if (my !== seq || !s.hello) return;
      if (!hasPanel(s.hello)) {
        // 旧版 Glance：旧投放区，第一次拖动也立刻显示
        if (opts.legacy) {
          legacyZone ??= opts.legacy();
          legacyZone.show(from);
        }
        return;
      }
      stopLegacy(); // 期间 Glance 升级到了协议 2：不能两个同时出现
      const lib = defaultLib(s.hello, s.recent);
      if (lib === null) return;
      panel?.remove();
      clearTimers();
      hello = s.hello;
      recent = s.recent;
      src = from;
      curLib = lib;
      tree = { dirs: [], truncated: false };
      expanded = new Set();
      panel = build();
      (typeof root === "function" ? root() : root).append(panel);
      render();
      void loadTree(lib);
    } catch {
      /* 后台不在 */
    }
  };

  const onStart = (e: Event) => {
    if (!e.isTrusted && !opts.allowUntrusted) return; // 页面脚本能伪造 dragstart，只认用户真实的拖动
    const from = imageSrc(e as DragEvent);
    if (from) void show(from);
  };
  const onLeave = (e: Event) => {
    const d = e as DragEvent;
    if (d.relatedTarget) return;
    const w = doc.defaultView;
    const out = !w || d.clientX <= 0 || d.clientY <= 0 || d.clientX >= w.innerWidth || d.clientY >= w.innerHeight;
    if (out) hide();
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Escape" && panel) hide();
  };

  doc.addEventListener("dragstart", onStart, true);
  doc.addEventListener("dragend", hide, true);
  doc.addEventListener("drop", hide); // 拖动源被页面移除时收不到 dragend；面板以外的松手不拦截
  doc.addEventListener("dragleave", onLeave, true);
  doc.addEventListener("keydown", onKey, true);
  return () => {
    hide();
    doc.removeEventListener("dragstart", onStart, true);
    doc.removeEventListener("dragend", hide, true);
    doc.removeEventListener("drop", hide);
    doc.removeEventListener("dragleave", onLeave, true);
    doc.removeEventListener("keydown", onKey, true);
    stopLegacy();
  };
}
