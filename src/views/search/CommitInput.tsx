import { useEffect, useRef, useState } from "react";

interface Props {
  label: string;
  /** 当前已提交的值（文字形式）；外部改了会同步进输入框。 */
  value: string;
  type?: "text" | "number" | "date";
  onCommit(text: string): void;
}

/**
 * 数字 / 日期输入：逐字输入不触发查询，失焦或回车才提交；
 * 弹层关闭（组件卸载）时没提交的内容也提交，不丢。提交后输入框回到最新的已提交值（输入无效时即还原）。
 */
export default function CommitInput({ label, value, type = "text", onCommit }: Props) {
  const [text, setText] = useState(value);
  const latest = useRef({ text, value, onCommit });
  latest.current = { text, value, onCommit };

  useEffect(() => setText(value), [value]);

  const commit = () => {
    const l = latest.current;
    if (l.text === l.value) return;
    l.onCommit(l.text);
    setText(l.value);
  };
  useEffect(() => () => {
    const l = latest.current;
    if (l.text !== l.value) l.onCommit(l.text);
  }, []);

  return (
    <input
      className="filter-input"
      type={type}
      inputMode={type === "number" ? "decimal" : undefined}
      aria-label={label}
      placeholder={type === "date" ? undefined : "—"}
      value={text}
      onChange={(e) => setText(e.target.value)}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          commit();
        }
      }}
    />
  );
}
