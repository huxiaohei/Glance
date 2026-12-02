interface Option<T extends string> { value: T; label: string }
interface Props<T extends string> {
  label: string;
  /** null 表示一项都没选中。 */
  value: T | null;
  options: Option<T>[];
  onChange(v: T): void;
}

/** 分段按钮（单选）：弹层里的“匹配 全部 / 任一”“横 / 竖 / 方”等共用。 */
export default function Segmented<T extends string>({ label, value, options, onChange }: Props<T>) {
  return (
    <div className="segmented" role="radiogroup" aria-label={label}>
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="radio"
          aria-checked={o.value === value}
          className={o.value === value ? "seg on" : "seg"}
          onClick={() => onChange(o.value)}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}
