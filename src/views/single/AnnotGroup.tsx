import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { isSearchRoot } from "../../lib/rootKind";
import { useCatalog } from "../../stores/catalog";
import { removeTags, addTags, setNote, setRating } from "../../app/annotActions";
import { addLibrary } from "../../app/libraryActions";
import type { AnnotFull, FileId } from "../../ipc/types";
import { t } from "../../i18n";
import { useAnnots } from "../../stores/annots";
import { useSingleUi } from "../../stores/singleUi";
import TagInput from "../common/TagInput";
import { useInLibrary } from "./useAnnotFull";

/** 备注最长字数（与后端一致）。 */
const MAX_NOTE = 2000;

/**
 * 备注：多行输入，失焦时提交一次（没改不提交），Esc 放弃本次修改；编辑中卸载（关掉面板、切图）时也提交。
 * `ready` 为假（annot_get 的应答还没到，不知道已有的备注）时只读，免得提交时盖掉已有备注。
 */
function NoteBox({ id, note, ready }: { id: FileId; note: string; ready: boolean }) {
  const [draft, setDraft] = useState(note);
  const st = useRef({ editing: false, dirty: false, draft: note, orig: note });
  // 没在改时跟随外部的变化（应答到达、撤销）
  useEffect(() => {
    const s = st.current;
    s.orig = note;
    if (!s.editing || !s.dirty) {
      s.draft = note;
      setDraft(note);
    }
  }, [note]);
  const commit = () => {
    const s = st.current;
    if (s.dirty && s.draft !== s.orig) {
      s.orig = s.draft;
      void setNote(id, s.draft);
    }
    s.dirty = false;
  };
  // id 由 key 固定：卸载时提交本次修改
  useEffect(() => () => commit(), []);

  const onKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key !== "Escape") return;
    e.preventDefault();
    e.stopPropagation();
    const s = st.current;
    s.dirty = false;
    s.draft = s.orig;
    setDraft(s.orig);
    e.currentTarget.blur();
  };

  return (
    <textarea
      className="annot-note"
      value={draft}
      maxLength={MAX_NOTE}
      placeholder={t("annot.notePlaceholder")}
      aria-label={t("annot.notePlaceholder")}
      rows={3}
      readOnly={!ready}
      onFocus={() => {
        st.current.editing = true;
      }}
      onChange={(e) => {
        if (!ready) return;
        st.current.draft = e.target.value;
        st.current.dirty = true;
        setDraft(e.target.value);
      }}
      onBlur={() => {
        const s = st.current;
        s.editing = false;
        commit();
        // 没改动（或已提交）：显示当前的备注，不留编辑期间没跟上的旧文字
        s.draft = s.orig;
        setDraft(s.orig);
      }}
      onKeyDown={onKeyDown}
    />
  );
}

/**
 * 详情面板最上面的“标注”组（设计 12.3）：标签胶囊（带 ✕）与“＋ 添加标签”输入（T 聚焦）、星级（点当前星级清除）、备注。
 * 标签与星级取自事件里的简要标注（随改动即时更新），没有时用 annot_get 的结果；备注原文只在 annot_get 里。
 * 不在素材库时换成一行说明与“设为素材库”按钮（需求 3.7）。
 */
export default function AnnotGroup({ id, full }: { id: FileId; full: AnnotFull | null }) {
  const inLib = useInLibrary(id);
  const brief = useAnnots((s) => s.map.get(id));
  const pending = useSingleUi((s) => s.tagFocusPending);
  const inSearch = useCatalog((s) => isSearchRoot(s.root));
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!pending || !inLib || !inputRef.current) return;
    inputRef.current.focus();
    useSingleUi.getState().clearTagFocus();
  }, [pending, inLib]);

  if (!inLib) {
    return (
      <section className="details-group">
        <h3 className="details-title">{t("details.group.annot")}</h3>
        <p className="annot-off">{t("annot.notLibrary")}</p>
        {!inSearch && (
          <div className="details-actions">
            <button type="button" className="details-btn" onClick={() => void addLibrary({ kind: "root" })}>
              {t("annot.makeLibrary")}
            </button>
          </div>
        )}
      </section>
    );
  }

  const src = brief ?? full;
  const tags = src?.tags ?? [];
  const rating = src?.rating ?? null;

  return (
    <section className="details-group">
      <h3 className="details-title">{t("details.group.annot")}</h3>
      <div className="annot-tags">
        {tags.map((tag) => (
          <span key={tag} className="annot-chip">
            <span className="annot-chip-name">{tag}</span>
            <button
              type="button"
              className="annot-chip-x"
              aria-label={t("annot.removeTag", { name: tag })}
              onClick={() => void removeTags([id], [tag])}
            >
              ✕
            </button>
          </span>
        ))}
        <TagInput
          inputRef={inputRef}
          exclude={tags}
          onPick={(name) => void addTags([id], [name])}
          onBackspaceEmpty={() => {
            if (tags.length > 0) void removeTags([id], [tags[tags.length - 1]]);
          }}
          onEscape={() => inputRef.current?.blur()}
        />
      </div>
      <div className="annot-stars" role="group" aria-label={t("annot.rating")}>
        {[1, 2, 3, 4, 5].map((n) => (
          <button
            key={n}
            type="button"
            className={`annot-star${rating !== null && n <= rating ? " on" : ""}`}
            aria-label={t(n === 1 ? "annot.star.one" : "annot.star", { n })}
            aria-pressed={rating === n}
            onClick={() => void setRating([id], rating === n ? null : n)}
          >
            ★
          </button>
        ))}
      </div>
      <NoteBox key={id} id={id} note={full?.note ?? ""} ready={full !== null} />
    </section>
  );
}
