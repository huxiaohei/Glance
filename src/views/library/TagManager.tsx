import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { ensureTags } from "../../app/annotActions";
import { deleteTag, renameTag } from "../../app/libraryActions";
import { t } from "../../i18n";
import type { TagInfo } from "../../ipc/types";
import { normalizeTag, tagKey } from "../../lib/tagSuggest";
import { useLibrary } from "../../stores/library";
import { useTagManager } from "../../stores/tagManager";
import { useModalFocus } from "../common/useModalFocus";
import "./tagManager.css";

const lastSegment = (name: string) => name.slice(name.lastIndexOf("/") + 1);

/** 正在改名的那一行：输入框、改成已有标签时的“将合并到 xxx”、不合法时的说明。回车提交，Esc 放弃。 */
function RenameRow({ tag, all, done }: { tag: TagInfo; all: TagInfo[]; done(): void }) {
  const [text, setText] = useState(tag.name);
  const [invalid, setInvalid] = useState(false);
  const norm = normalizeTag(text);
  const key = norm === null ? null : tagKey(norm);
  const into = key === null || key === tagKey(tag.name) ? undefined : all.find((x) => tagKey(x.name) === key);

  const onKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    e.stopPropagation();
    if (e.key === "Escape") {
      e.preventDefault();
      done();
    } else if (e.key === "Enter") {
      e.preventDefault();
      if (norm === null) {
        setInvalid(true);
        return;
      }
      done();
      if (norm !== tag.name) void renameTag(tag.name, norm);
    }
  };

  return (
    <div className="tagm-edit">
      <input
        type="text"
        aria-label={t("tagManager.renameLabel")}
        aria-invalid={invalid}
        value={text}
        autoFocus
        onChange={(e) => {
          setText(e.target.value);
          setInvalid(false);
        }}
        onKeyDown={onKeyDown}
        onBlur={done}
      />
      {into && <div className="tagm-merge">{t("tagManager.mergeInto", { name: into.name })}</div>}
      {invalid && <div className="tagm-invalid" role="alert">{t("tagManager.invalid")}</div>}
    </div>
  );
}

/** 标签管理面板（设计 12.6）：按层级缩进列出全部标签与使用次数，每行“改名”“删除”，改动立即生效、可撤销。 */
export default function TagManager() {
  const open = useTagManager((s) => s.open);
  const tags = useLibrary((s) => s.tags);
  const [editing, setEditing] = useState<string | null>(null);
  const panel = useRef<HTMLDivElement>(null);
  useModalFocus(panel, open);

  useEffect(() => {
    if (open && tags === null) ensureTags();
  }, [open, tags]);
  useEffect(() => {
    if (!open) setEditing(null);
  }, [open]);

  // 改名结束后焦点放回这一行的“改名”；行已不在（改名或删除后列表刷新）或焦点掉到了 body 时放回面板，
  // 免得之后的按键落到面板外面（全局快捷键另有 useKeyboard 的门控兜底）
  const lastEdited = useRef<string | null>(null);
  // 用 useEffect 且排在 useModalFocus 之后：打开时它先记下原焦点再聚焦面板，这里不抢在前面
  useEffect(() => {
    const box = panel.current;
    if (!open || !box) return;
    if (editing !== null) {
      lastEdited.current = editing;
      return;
    }
    const name = lastEdited.current;
    lastEdited.current = null;
    if (name !== null) {
      const row = [...box.querySelectorAll<HTMLElement>(".tagm-row")].find((r) => r.dataset.tag === name);
      const btn = row?.querySelector<HTMLElement>("button[data-act=rename]");
      if (btn) {
        btn.focus();
        return;
      }
    }
    const active = document.activeElement;
    if (!active || active === document.body) box.focus();
  });

  if (!open) return null;
  const close = () => useTagManager.getState().close();
  const list = tags ?? [];

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    // 面板里的按键不交给应用的快捷键（与加标签弹层一样）
    e.stopPropagation();
    if (e.key === "Escape") {
      e.preventDefault();
      close();
    }
  };

  return (
    <div className="tagm-backdrop" onClick={close}>
      <div
        ref={panel}
        className="tagm-panel"
        role="dialog"
        aria-modal="true"
        aria-label={t("tagManager.title")}
        tabIndex={-1}
        onClick={(e) => e.stopPropagation()}
        onKeyDown={onKeyDown}
      >
        <div className="tagm-head">
          <h2 className="tagm-title">{t("tagManager.title")}</h2>
          <button type="button" onClick={close}>{t("tagManager.close")}</button>
        </div>
        {tags !== null && list.length === 0 && <p className="tagm-empty">{t("tagManager.empty")}</p>}
        <div className="tagm-list">
          {list.map((tag) => (
            <div key={tag.name} className="tagm-row" data-tag={tag.name} style={{ paddingLeft: 12 + tag.depth * 16 }} title={tag.name}>
              {editing === tag.name ? (
                <RenameRow tag={tag} all={list} done={() => setEditing(null)} />
              ) : (
                <>
                  <span className="tagm-name">{lastSegment(tag.name)}</span>
                  <span className="tagm-count">{tag.count}</span>
                  <span className="tagm-actions">
                    <button type="button" data-act="rename" onClick={() => setEditing(tag.name)}>
                      {t("tagManager.rename")}
                    </button>
                    <button type="button" data-act="delete" onClick={() => void deleteTag(tag.name)}>
                      {t("tagManager.delete")}
                    </button>
                  </span>
                </>
              )}
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}
