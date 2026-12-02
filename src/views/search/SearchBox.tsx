import { useCallback, useEffect, useRef, useState, type KeyboardEvent } from "react";
import { ensureTags } from "../../app/annotActions";
import { popup } from "../../app/nativeMenu";
import { clearSearch, similarFromProbe } from "../../app/searchActions";
import { useSearchDropOver } from "../../app/searchDrop";
import { registerSearchFocus } from "../../app/searchFocus";
import { searchProbeClipboard } from "../../ipc/api";
import type { SearchQuery, SearchScope, TagsCond } from "../../ipc/types";
import { t } from "../../i18n";
import { defaultScope, isEmpty, setCond, stripHashTag } from "../../lib/searchQuery";
import { suggestTags, tagKey } from "../../lib/tagSuggest";
import { useCatalog } from "../../stores/catalog";
import { useLibrary } from "../../stores/library";
import { useSearch } from "../../stores/search";
import "../common/tags.css";
import "./search.css";

/** 输入停手多久后才写进查询（设计 10.1）。 */
export const SEARCH_DEBOUNCE_MS = 150;

const HASH = /(^|\s)#([^\s#]*)$/;
const MAX_SUGGEST = 8;

/** 标签提示：只列已有的标签（搜索里没有“新建标签”）；`#` 后还没输入时列使用次数最多的。 */
function suggestionsFor(value: string, all: { name: string; count: number; depth: number }[], exclude: string[]): string[] {
  const m = HASH.exec(value);
  if (!m) return [];
  const frag = m[2];
  if (frag === "") {
    const skip = new Set(exclude.map(tagKey));
    return [...all].filter((x) => !skip.has(tagKey(x.name))).sort((a, b) => b.count - a.count).slice(0, MAX_SUGGEST).map((x) => x.name);
  }
  return suggestTags(frag, all, exclude, MAX_SUGGEST).filter((s) => !s.isNew).map((s) => s.name);
}

function withTag(c: TagsCond | undefined, name: string): TagsCond {
  if (!c || "none" in c) return { names: [name], mode: "all" };
  return c.names.some((n) => tagKey(n) === tagKey(name)) ? c : { ...c, names: [...c.names, name] };
}

const scopeValue = (s: SearchScope): string => (s.kind === "lib" ? `lib:${s.id}` : s.kind);
const scopeOf = (v: string): SearchScope =>
  v.startsWith("lib:") ? { kind: "lib", id: Number(v.slice(4)) } : v === "all" ? { kind: "all" } : { kind: "folder" };

/**
 * 工具栏正中的搜索框（设计 10.1）：输入防抖 150 ms 后只写进查询（查询订阅负责查询或进入搜索会话），
 * 组字期间不写；`#` 弹标签提示，选中后变成标签条件；右端范围下拉与“…”菜单。
 * Esc：提示开着先关提示；有文字或条件 → 清空搜索并仍聚焦；已空 → 失焦。
 */
export default function SearchBox() {
  const query = useSearch((s) => s.query);
  const root = useCatalog((s) => s.root);
  const rootLibs = useLibrary((s) => s.rootLibs);
  const libraries = useLibrary((s) => s.libraries);
  const allTags = useLibrary((s) => s.tags);
  const over = useSearchDropOver((s) => s.over);

  const [value, setValue] = useState(query.text);
  const [active, setActive] = useState(-1);
  const [dismissed, setDismissed] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const composing = useRef(false);
  /** 最近一次写进查询（或从查询读回）的文字；查询的文字与它不同就是外部改的。 */
  const committed = useRef(query.text);
  const dismissedRef = useRef(false);

  const excluded = query.tags && "names" in query.tags ? query.tags.names : [];
  const items = dismissed ? [] : suggestionsFor(value, allTags ?? [], excluded);
  const open = items.length > 0;

  useEffect(() => {
    if (value.includes("#") && allTags === null) ensureTags();
  }, [value, allTags]);

  useEffect(() => registerSearchFocus(() => {
    inputRef.current?.focus();
    inputRef.current?.select();
  }), []);

  useEffect(() => () => {
    if (timer.current !== null) clearTimeout(timer.current);
  }, []);

  // 查询的文字被外部改了（清空搜索、会话恢复等）：输入框跟着变
  useEffect(() => {
    if (query.text === committed.current) return;
    committed.current = query.text;
    if (timer.current !== null) clearTimeout(timer.current);
    timer.current = null;
    setValue(query.text);
  }, [query.text]);

  // 没在搜索时范围跟随默认（根在素材库里或在搜索会话里是全部素材库）；换根与素材库关系变化时重算
  useEffect(() => {
    const q = useSearch.getState().query;
    if (!isEmpty(q)) return;
    const scope = defaultScope(root, rootLibs);
    if (scopeValue(q.scope) !== scopeValue(scope)) useSearch.getState().setQuery({ ...q, scope });
  }, [root, rootLibs]);

  /** 写进查询的文字：提示开着时 `#片段` 还没成为条件，不当文字去查。 */
  const textFor = useCallback((v: string): string => {
    if (dismissedRef.current) return v;
    const tags = useLibrary.getState().tags ?? [];
    const q = useSearch.getState().query;
    const ex = q.tags && "names" in q.tags ? q.tags.names : [];
    return suggestionsFor(v, tags, ex).length > 0 ? stripHashTag(v, "") : v;
  }, []);

  const commit = useCallback((v: string) => {
    if (timer.current !== null) clearTimeout(timer.current);
    timer.current = null;
    const text = textFor(v);
    committed.current = text;
    const q = useSearch.getState().query;
    if (q.text !== text) useSearch.getState().setQuery({ ...q, text });
  }, [textFor]);

  const schedule = (v: string) => {
    if (timer.current !== null) clearTimeout(timer.current);
    timer.current = setTimeout(() => commit(v), SEARCH_DEBOUNCE_MS);
  };

  const pick = (name: string) => {
    const text = stripHashTag(value, name);
    setValue(text);
    setActive(-1);
    if (timer.current !== null) clearTimeout(timer.current);
    timer.current = null;
    committed.current = text;
    const q = useSearch.getState().query;
    useSearch.getState().setQuery(setCond({ ...q, text }, { tags: withTag(q.tags, name) }) as SearchQuery);
  };

  const onChange = (v: string) => {
    setValue(v);
    setActive(-1);
    dismissedRef.current = false;
    setDismissed(false);
    if (composing.current) return;
    schedule(v);
  };

  const onKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    // WebKit 用回车 / Esc 结束组字时补一个 isComposing 为假、keyCode 为 229 的 keydown：同样不处理
    if (e.nativeEvent.isComposing || e.keyCode === 229) return;
    if (open && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
      e.preventDefault();
      const step = e.key === "ArrowDown" ? 1 : -1;
      setActive((a) => (a + step + items.length) % items.length);
      return;
    }
    if (open && (e.key === "Enter" || e.key === "Tab")) {
      e.preventDefault();
      pick(items[active >= 0 ? active : 0]);
      return;
    }
    if (e.key === "Enter") {
      e.preventDefault();
      commit(value);
      return;
    }
    if (e.key !== "Escape") return;
    e.preventDefault();
    e.stopPropagation();
    if (open) {
      dismissedRef.current = true;
      setDismissed(true);
      return;
    }
    const empty = isEmpty(useSearch.getState().query);
    if (value !== "" || !empty) {
      if (timer.current !== null) clearTimeout(timer.current);
      timer.current = null;
      committed.current = "";
      setValue("");
      void clearSearch();
      return;
    }
    // 已空：收起空的筛选条，焦点交回网格
    useSearch.getState().closeBar();
    inputRef.current?.blur();
  };

  const onMore = () => {
    void popup([{
      kind: "item",
      label: t("search.similarClipboard"),
      enabled: true,
      run: () => void similarFromProbe(searchProbeClipboard),
    }]).catch(() => {});
  };

  const onScope = (v: string) => {
    const q = useSearch.getState().query;
    useSearch.getState().setQuery({ ...q, scope: scopeOf(v) });
  };

  return (
    <div className={`search-box${over ? " drop-over" : ""}`} data-search-box>
      <svg className="search-icon" width="13" height="13" viewBox="0 0 16 16" aria-hidden="true">
        <circle cx="7" cy="7" r="5" fill="none" stroke="currentColor" strokeWidth="1.5" />
        <path d="M11 11l3.5 3.5" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" />
      </svg>
      <input
        ref={inputRef}
        type="search"
        className="search-input"
        value={value}
        placeholder={t("search.placeholder")}
        aria-label={t("search.box")}
        spellCheck={false}
        autoComplete="off"
        onChange={(e) => onChange(e.target.value)}
        onCompositionStart={() => {
          composing.current = true;
          if (timer.current !== null) clearTimeout(timer.current);
          timer.current = null;
        }}
        onCompositionEnd={(e) => {
          composing.current = false;
          schedule(e.currentTarget.value);
        }}
        onKeyDown={onKeyDown}
      />
      {open && (
        <ul className="tag-suggest search-suggest" role="listbox" aria-label={t("search.tagSuggest")}>
          {items.map((name, i) => (
            <li
              key={name}
              role="option"
              aria-selected={i === active}
              className={`tag-suggest-item${i === active ? " active" : ""}`}
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => pick(name)}
            >
              {name}
            </li>
          ))}
        </ul>
      )}
      <select className="search-scope" aria-label={t("search.scope")} value={scopeValue(query.scope)} onChange={(e) => onScope(e.target.value)}>
        <option value="folder">{t("search.scope.folder")}</option>
        {libraries.length > 0 && <option value="all">{t("search.scope.all")}</option>}
        {libraries.map((l) => <option key={l.id} value={`lib:${l.id}`}>{l.name}</option>)}
      </select>
      <button type="button" className="search-more" aria-label={t("search.more")} title={t("search.more")} onClick={onMore}>
        …
      </button>
    </div>
  );
}
