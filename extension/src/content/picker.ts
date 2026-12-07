import type { Hello } from "../shared/proto";
import type { Target } from "../shared/targets";
import { validFolderName } from "./panelModel";

const open = new WeakMap<ShadowRoot, () => void>();
const msg = (k: string) => chrome.i18n.getMessage(k);

/** 目录选择框：素材库列表 → 逐层进入子目录 → “收进这里”。Esc 或点外面返回 `null`。 */
export function openPicker(
  root: ShadowRoot,
  hello: Hello,
  listDirs: (lib: string, rel: string) => Promise<string[]>,
  opts?: { lib?: string },
): Promise<Target | null> {
  open.get(root)?.(); // 已有一个在开着：先关掉（它返回 null），不叠加
  return new Promise((resolve) => {
    const backdrop = document.createElement("div");
    backdrop.className = "backdrop";
    const panel = document.createElement("div");
    panel.className = "panel picker";
    backdrop.append(panel);
    root.append(backdrop);

    let lib: string | null = hello.libs.some((l) => l.uid === opts?.lib && !l.offline) ? (opts?.lib as string) : null;
    let inputRow: HTMLElement | null = null;
    let rel = "";
    let seq = 0;
    let done = false;

    const finish = (t: Target | null) => {
      if (done) return;
      done = true;
      if (open.get(root) === cancelSelf) open.delete(root);
      document.removeEventListener("keydown", onKey, true);
      backdrop.remove();
      resolve(t);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        if (inputRow) {
          inputRow.remove();
          inputRow = null;
          return;
        }
        finish(null);
      }
    };
    const cancelSelf = () => finish(null);
    open.set(root, cancelSelf);
    document.addEventListener("keydown", onKey, true);
    backdrop.addEventListener("mousedown", (e) => {
      if (e.target === backdrop) finish(null);
    });

    const btn = (text: string, attrs: Record<string, string>, cls = "") => {
      const b = document.createElement("button");
      b.textContent = text;
      if (cls) b.className = cls;
      Object.assign(b.dataset, attrs);
      return b;
    };

    const render = async () => {
      const my = ++seq;
      inputRow = null;
      panel.replaceChildren();
      const list = document.createElement("div");
      list.className = "list";
      if (lib === null) {
        for (const l of hello.libs) {
          const b = btn(l.name, { lib: l.uid });
          b.disabled = l.offline;
          b.addEventListener("click", () => {
            lib = l.uid;
            rel = "";
            void render();
          });
          list.append(b);
        }
        if (hello.libs.length === 0) list.append(Object.assign(document.createElement("div"), { className: "empty", textContent: msg("picker_noLibrary") }));
        panel.append(list);
        return;
      }
      const name = hello.libs.find((l) => l.uid === lib)?.name ?? "";
      const path = document.createElement("div");
      path.className = "path";
      path.textContent = rel ? `${name} / ${rel.split("/").join(" / ")}` : name;
      const back = btn(msg("picker_back"), { action: "back" });
      back.addEventListener("click", () => {
        if (rel) rel = rel.split("/").slice(0, -1).join("/");
        else lib = null;
        void render();
      });
      const here = lib;
      const confirm = btn(msg("picker_here"), { action: "confirm" }, "primary");
      confirm.addEventListener("click", () => finish({ lib: here, rel }));
      const cancel = btn(msg("picker_cancel"), { action: "cancel" });
      cancel.addEventListener("click", () => finish(null));
      const foot = document.createElement("div");
      foot.className = "foot";
      const newDir = btn(msg("picker_newDir"), { action: "newDir" });
      newDir.addEventListener("click", () => {
        if (inputRow) {
          inputRow.querySelector("input")?.focus();
          return;
        }
        const row = document.createElement("div");
        row.className = "newdir";
        const input = document.createElement("input");
        input.type = "text";
        const bad = document.createElement("div");
        bad.className = "bad";
        for (const t of ["keyup", "keypress"]) input.addEventListener(t, (e) => e.stopPropagation());
        input.addEventListener("keydown", (e) => {
          e.stopPropagation(); // 输入框里的键不交给页面
          if (e.key !== "Enter" || e.isComposing || e.keyCode === 229) return;
          e.preventDefault();
          if (!validFolderName(input.value)) {
            input.setAttribute("aria-invalid", "true");
            bad.textContent = msg("picker_badName");
            return;
          }
          finish({ lib: here, rel: rel ? `${rel}/${input.value}` : input.value });
        });
        input.addEventListener("input", () => {
          input.removeAttribute("aria-invalid");
          bad.textContent = "";
        });
        row.append(input, bad);
        inputRow = row;
        panel.insertBefore(row, list);
        input.focus();
      });
      foot.append(newDir, cancel, confirm);
      panel.append(path, back, list, foot);

      let dirs: string[] = [];
      try {
        dirs = await listDirs(here, rel);
      } catch {
        /* 读不出按空处理 */
      }
      if (my !== seq || done) return; // 期间又换了层
      for (const d of dirs) {
        const b = btn(d, { dir: d });
        b.addEventListener("click", () => {
          rel = rel ? `${rel}/${d}` : d;
          void render();
        });
        list.append(b);
      }
      if (dirs.length === 0) list.append(Object.assign(document.createElement("div"), { className: "empty", textContent: msg("picker_noDirs") }));
    };
    void render();
  });
}
