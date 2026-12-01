import { useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { addTags, inLibrary, removeTags } from "../../app/annotActions";
import type { FileId } from "../../ipc/types";
import { t } from "../../i18n";
import { tagKey } from "../../lib/tagSuggest";
import { tagStates } from "../../lib/tagTriState";
import { useAnnots } from "../../stores/annots";
import { useTagEditor } from "../../stores/tagEditor";
import TagInput from "./TagInput";
import "./tags.css";

interface Props {
  ids: FileId[];
  anchor: { x: number; y: number };
  onClose(): void;
}

type RowState = "all" | "some" | "none";

const MARGIN = 8;

/**
 * 加标签弹层（设计 12.4）：列出这些图已有的标签（全部有 = 勾、部分有 = 半勾；点半勾变全部有，点勾变全部没有）与输入框。
 * 每次改动立即生效，不设确定按钮；整个弹层打开期间的改动合成一步撤销：第一次改动不带 extend，之后都带第一次拿到的撤销号。
 * 改动按顺序一个接一个发（后一个要用前一个的撤销号）；关掉弹层不影响已经排队的改动。
 * 不在素材库里的图不发给后端，底部说明张数。
 */
export default function TagEditor({ ids, anchor, onClose }: Props) {
  const map = useAnnots((s) => s.map);
  const libIds = useMemo(() => ids.filter(inLibrary), [ids]);
  const outside = ids.length - libIds.length;
  // 这次打开期间出现过的标签：去掉后仍留一行，可以再勾上
  const [seen, setSeen] = useState<string[]>(() => tagStates(libIds, map).map((r) => r.name));
  const states = tagStates(libIds, map);
  const stateOf = new Map(states.map((r) => [tagKey(r.name), r.state]));
  const rows: { name: string; state: RowState }[] = [];
  const keys = new Set<string>();
  for (const name of [...seen, ...states.map((r) => r.name)]) {
    const k = tagKey(name);
    if (keys.has(k)) continue;
    keys.add(k);
    rows.push({ name, state: stateOf.get(k) ?? "none" });
  }

  // 改动队列与撤销号：放在 ref 里，组件卸载后排队中的改动照样按顺序发完
  const session = useRef<{ queue: Promise<void>; token: number | null }>({ queue: Promise.resolve(), token: null });
  const enqueue = (work: (extend: number | undefined) => Promise<number | null>) => {
    const s = session.current;
    s.queue = s.queue.then(async () => {
      const token = await work(s.token ?? undefined);
      if (token !== null) {
        s.token = token;
        useTagEditor.getState().setToken(token);
      }
    });
  };
  const add = (name: string) => {
    setSeen((list) => (list.some((x) => tagKey(x) === tagKey(name)) ? list : [...list, name]));
    enqueue((extend) => addTags(libIds, [name], extend));
  };
  const remove = (name: string) => enqueue((extend) => removeTags(libIds, [name], extend));

  // 位置：夹在窗口里
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState(anchor);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const w = el.offsetWidth;
    const h = el.offsetHeight;
    setPos({
      x: Math.max(MARGIN, Math.min(anchor.x, window.innerWidth - w - MARGIN)),
      y: Math.max(MARGIN, Math.min(anchor.y, window.innerHeight - h - MARGIN)),
    });
  }, [anchor]);

  // 点弹层外面关闭
  useEffect(() => {
    const onDown = (e: PointerEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) onClose();
    };
    document.addEventListener("pointerdown", onDown, true);
    return () => document.removeEventListener("pointerdown", onDown, true);
  }, [onClose]);

  // 弹层里的按键不交给全局快捷键；Esc 关闭
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    e.stopPropagation();
    if (e.key === "Escape") {
      e.preventDefault();
      onClose();
    }
  };

  const allTags = rows.filter((r) => r.state === "all").map((r) => r.name);

  return (
    <div
      ref={ref}
      className="tag-editor"
      role="dialog"
      aria-label={t("annot.tagEditor")}
      style={{ left: pos.x, top: pos.y }}
      onKeyDown={onKeyDown}
    >
      {rows.length > 0 && (
        <div className="tag-editor-rows">
          {rows.map((r) => (
            <button
              key={tagKey(r.name)}
              type="button"
              className="tag-editor-row"
              data-state={r.state}
              role="checkbox"
              aria-checked={r.state === "all" ? true : r.state === "some" ? "mixed" : false}
              onClick={() => (r.state === "all" ? remove(r.name) : add(r.name))}
            >
              <span className="tag-editor-check" aria-hidden="true">
                {r.state === "all" ? "✓" : r.state === "some" ? "–" : ""}
              </span>
              <span className="tag-editor-name">{r.name}</span>
            </button>
          ))}
        </div>
      )}
      <TagInput exclude={allTags} onPick={add} onEscape={onClose} autoFocus />
      {outside > 0 && <div className="tag-editor-note">{t("annot.notInLibraryTag", { n: outside })}</div>}
    </div>
  );
}
