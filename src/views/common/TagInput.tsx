import { useEffect, useState, type KeyboardEvent, type Ref } from "react";
import { ensureTags } from "../../app/annotActions";
import { t } from "../../i18n";
import { normalizeTag, suggestTags, tagKey } from "../../lib/tagSuggest";
import { useLibrary } from "../../stores/library";
import "./tags.css";

interface Props {
  /** 已经有的标签：不出现在提示里 */
  exclude: string[];
  onPick(name: string): void;
  /** 输入为空时按 Backspace（去掉最后一个标签） */
  onBackspaceEmpty?(): void;
  /** 输入为空时按 Esc；不给则只清空输入 */
  onEscape?(): void;
  inputRef?: Ref<HTMLInputElement>;
  autoFocus?: boolean;
}

/**
 * 添加标签的输入框与下拉提示（设计 12.4）：先前缀匹配、再包含匹配，按使用次数排；输入的是新标签时最后一项是“新建标签 xxx”。
 * 回车加上：方向键选中了某项时取那一项，否则取输入（与已有标签同键时用已有的写法）。
 */
export default function TagInput({ exclude, onPick, onBackspaceEmpty, onEscape, inputRef, autoFocus }: Props) {
  const all = useLibrary((s) => s.tags);
  const [value, setValue] = useState("");
  const [active, setActive] = useState(-1);
  useEffect(() => {
    if (all === null) ensureTags();
  }, [all]);
  const items = suggestTags(value, all ?? [], exclude);

  const pick = (name: string) => {
    setValue("");
    setActive(-1);
    onPick(name);
  };

  const onKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.nativeEvent.isComposing) return;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      if (items.length === 0) return;
      const step = e.key === "ArrowDown" ? 1 : -1;
      // -1 表示没选中任何一项（回车取输入本身），在它与各项之间循环
      setActive((a) => {
        const next = a + step;
        return next >= items.length ? -1 : next < -1 ? items.length - 1 : next;
      });
      return;
    }
    if (e.key === "Enter") {
      e.preventDefault();
      const chosen = active >= 0 && active < items.length ? items[active].name : normalizeTag(value);
      if (chosen === null) return;
      const k = tagKey(chosen);
      if (exclude.some((x) => tagKey(x) === k)) {
        setValue("");
        return;
      }
      pick((all ?? []).find((x) => tagKey(x.name) === k)?.name ?? chosen);
      return;
    }
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      if (value !== "") {
        setValue("");
        setActive(-1);
      } else onEscape?.();
      return;
    }
    if (e.key === "Backspace" && value === "") onBackspaceEmpty?.();
  };

  return (
    <div className="tag-input">
      <input
        ref={inputRef}
        type="text"
        value={value}
        placeholder={t("annot.addTag")}
        aria-label={t("annot.addTag")}
        autoFocus={autoFocus}
        spellCheck={false}
        onChange={(e) => {
          setValue(e.target.value);
          setActive(-1);
        }}
        onKeyDown={onKeyDown}
      />
      {items.length > 0 && (
        <ul className="tag-suggest" role="listbox">
          {items.map((s, i) => (
            <li
              key={`${s.isNew ? "new:" : ""}${s.name}`}
              role="option"
              aria-selected={i === active}
              className={`tag-suggest-item${i === active ? " active" : ""}${s.isNew ? " new" : ""}`}
              // 按下时不让输入框失焦
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => pick(s.name)}
            >
              {s.isNew ? t("annot.newTag", { name: s.name }) : s.name}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
