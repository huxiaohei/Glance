// 工具栏弹层（草图 06）：连接状态、收进哪里、同时加标签、四个动作。
import "./popup.css";
import type { CountMsg, DirsMsg, HelloMsg, ShotMsg, CollectFromMsg, StateReply } from "../shared/messages";
import { connState, type Conn } from "../shared/conn";
import type { Hello } from "../shared/proto";
import { sanitizeTags } from "../shared/tags";
import { dialogTargets, targetLabel, type Target } from "../shared/targets";
import { setTags } from "../shared/storage";

const msg = (k: string, s?: string | string[]) => chrome.i18n.getMessage(k, s);

export { connState };

const el = <K extends keyof HTMLElementTagNameMap>(tag: K, cls = "", text = "") => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text) e.textContent = text;
  return e;
};

const send = <T>(m: HelloMsg | CountMsg | DirsMsg | ShotMsg | CollectFromMsg): Promise<T> => chrome.runtime.sendMessage(m) as Promise<T>;

const CONN_KEY: Record<Conn, string> = {
  checking: "popup_checking",
  ok: "popup_connected",
  noHost: "popup_noHost",
  hostOld: "popup_hostOld",
  extOld: "popup_extOld",
};

export async function initPopup(root: HTMLElement): Promise<void> {
  let hello: Hello | null = null;
  let helloErr: string | null = null;
  let resolved = false;
  let draft = ""; // 标签输入框里还没回车的文字：重绘时保留
  let recent: Target[] = [];
  let tags: string[] = [];
  let target: Target = { lib: null, rel: "" };
  let count: number | null = null;
  let browsing = false;

  const render = () => {
    const hadFocus = root.contains(document.activeElement) && (document.activeElement as HTMLElement)?.dataset?.field === "tag";
    root.replaceChildren();
    const conn: Conn = resolved ? connState(hello, helloErr) : "checking";
    const usable = resolved && conn === "ok" && !!hello && hello.libs.length > 0;
    const live = conn === "ok" && !!hello;

    // 头
    const head = el("div", "ph");
    head.append(el("b", "", "Glance"));
    const dot = el("span", conn === "ok" ? "dot ok" : "dot");
    dot.dataset.field = "dot";
    const status = el("span", "status", msg(CONN_KEY[conn]));
    status.dataset.field = "status";
    const about = el("a", "about", msg("popup_settings"));
    about.setAttribute("href", "#");
    about.addEventListener("click", (e) => {
      e.preventDefault();
      void chrome.runtime.openOptionsPage();
    });
    head.append(dot, status, el("span", "spacer"), about);
    root.append(head);

    const body = el("div", "pb");
    root.append(body);

    if (browsing && hello) {
      renderBrowse(body, hello);
      return;
    }

    // 目标
    body.append(el("div", "lab", msg("popup_into")));
    const select = el("select", "sel");
    select.dataset.field = "target";
    select.disabled = !usable;
    const list = hello ? dialogTargets(recent, hello) : [{ lib: null, rel: "" } as Target];
    if (!list.some((t) => t.lib === target.lib && t.rel === target.rel)) list.push(target);
    const name = (t: Target) => (hello ? targetLabel(t, hello, msg) : "") || (t.lib === null ? msg("dialog_inbox") : t.rel);
    list.forEach((t, i) => {
      const o = el("option", "", name(t));
      o.value = String(i);
      if (t.lib === target.lib && t.rel === target.rel) o.selected = true;
      select.append(o);
    });
    const other = el("option", "", msg("popup_pickOther"));
    other.value = "other";
    select.append(other);
    select.addEventListener("change", () => {
      if (select.value === "other") {
        browsing = true;
        render();
        return;
      }
      target = list[Number(select.value)] ?? target;
    });
    body.append(select);

    // 标签
    body.append(el("div", "lab tagslab", msg("popup_tags")));
    const tagBox = el("div", "sel tagbox");
    const input = el("input", "taginput");
    input.dataset.field = "tag";
    input.placeholder = msg("popup_tagHint");
    input.value = draft;
    input.addEventListener("input", () => (draft = input.value));
    const drawTags = () => {
      tagBox.replaceChildren(
        ...tags.map((t) => {
          const chip = el("span", "token", t);
          chip.dataset.tag = t;
          const x = el("button", "x", "✕");
          x.dataset.action = "untag";
          x.setAttribute("aria-label", msg("dialog_tagRemove"));
          x.addEventListener("click", () => {
            tags = tags.filter((y) => y !== t);
            void setTags(tags).catch(() => undefined);
            drawTags();
          });
          chip.append(x);
          return chip;
        }),
        input,
      );
    };
    input.addEventListener("keydown", (e) => {
      if (e.key !== "Enter") return;
      e.preventDefault();
      const next = sanitizeTags([...tags, input.value]);
      input.value = "";
      draft = "";
      if (next.length !== tags.length) {
        tags = next;
        void setTags(tags).catch(() => undefined);
      }
      drawTags();
      input.focus();
    });
    drawTags();
    if (hadFocus) input.focus();
    body.append(tagBox);

    // 动作
    const acts = el("div", "acts");
    const act = (id: string, title: string, sub: string, run: () => void, primary = false, needPage = false) => {
      const b = el("button", primary ? "act pri" : "act");
      b.dataset.action = id;
      b.append(el("span", "", title), el("small", "", sub));
      b.disabled = !usable || (needPage && count === null);
      b.addEventListener("click", () => {
        run();
        window.close();
      });
      acts.append(b);
    };
    const shot = (mode: ShotMsg["mode"]) => () => void send<void>({ type: "glance:shot", mode, target }).catch(() => undefined);
    act(
      "collect",
      msg("popup_actCollect"),
      count === null ? msg("popup_actCollectNone") : msg("popup_actCollectCount", String(count)),
      () => void send<void>({ type: "glance:collectPageFrom", target }).catch(() => undefined),
      true,
      true,
    );
    act("region", msg("popup_actRegion"), msg("popup_actRegionSub"), shot("region"), false, true);
    act("visible", msg("popup_actVisible"), msg("popup_actVisibleSub"), shot("visible"));
    act("full", msg("popup_actFull"), msg("popup_actFullSub"), shot("full"), false, true);
    body.append(acts);

    if (live && hello && hello.libs.length === 0) {
      const warn = el("div", "warn", msg("popup_needLibrary"));
      warn.dataset.field = "needLibrary";
      body.append(warn);
    }
  };

  /** 弹层内逐层浏览：素材库 → 子目录 → “收进这里”。 */
  const renderBrowse = (body: HTMLElement, h: Hello) => {
    let lib: string | null = null;
    let rel = "";
    let seq = 0;
    const draw = async () => {
      const my = ++seq;
      body.replaceChildren();
      const list = el("div", "list");
      if (lib === null) {
        for (const l of h.libs) {
          const b = el("button", "row", l.name);
          b.dataset.lib = l.uid;
          b.disabled = l.offline;
          b.addEventListener("click", () => {
            lib = l.uid;
            rel = "";
            void draw();
          });
          list.append(b);
        }
        if (h.libs.length === 0) list.append(el("div", "empty", msg("picker_noLibrary")));
        const cancel = el("button", "row", msg("picker_cancel"));
        cancel.dataset.action = "cancel";
        cancel.addEventListener("click", () => {
          browsing = false;
          render();
        });
        body.append(list, cancel);
        return;
      }
      const here = lib;
      const libName = h.libs.find((l) => l.uid === here)?.name ?? "";
      const path = el("div", "lab", rel ? `${libName} / ${rel.split("/").join(" / ")}` : libName);
      const back = el("button", "row", msg("picker_back"));
      back.dataset.action = "back";
      back.addEventListener("click", () => {
        if (rel) rel = rel.split("/").slice(0, -1).join("/");
        else lib = null;
        void draw();
      });
      const confirm = el("button", "row primary", msg("picker_here"));
      confirm.dataset.action = "confirm";
      confirm.addEventListener("click", () => {
        target = { lib: here, rel };
        browsing = false;
        render();
      });
      body.append(path, back, list, confirm);
      let dirs: string[] = [];
      try {
        const r = await send<{ ok: boolean; dirs?: string[] }>({ type: "glance:dirs", lib: here, rel });
        if (r?.ok && Array.isArray(r.dirs)) dirs = r.dirs;
      } catch {
        /* 读不出按空处理 */
      }
      if (my !== seq || !browsing) return;
      for (const d of dirs) {
        const b = el("button", "row", d);
        b.dataset.dir = d;
        b.addEventListener("click", () => {
          rel = rel ? `${rel}/${d}` : d;
          void draw();
        });
        list.append(b);
      }
      if (dirs.length === 0) list.append(el("div", "empty", msg("picker_noDirs")));
    };
    void draw();
  };

  render();
  // 本页图片数：页面里没有脚本（浏览器内部页等）时没有数字，需要页面的动作置灰
  void send<{ count: number | null }>({ type: "glance:countImages" })
    .then((r) => {
      count = typeof r?.count === "number" ? r.count : null;
      if (!browsing) render();
    })
    .catch(() => undefined);
  try {
    const s = await send<StateReply>({ type: "glance:hello" });
    hello = s?.hello ?? null;
    helloErr = s?.helloErr ?? null;
    recent = s?.recent ?? [];
    tags = sanitizeTags(s?.tags ?? []);
  } catch {
    hello = null;
  }
  resolved = true;
  render();
}

const rootEl = typeof document === "undefined" ? null : document.getElementById("root");
if (rootEl) void initPopup(rootEl);
