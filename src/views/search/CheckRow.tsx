interface Props {
  /** 无障碍名与默认显示文字。 */
  name: string;
  /** 显示文字（缺省用 name）。 */
  text?: string;
  count?: number;
  checked: boolean;
  disabled?: boolean;
  indent?: number;
  onToggle(): void;
}

/** 弹层里的一行复选项。 */
export default function CheckRow({ name, text, count, checked, disabled, indent = 0, onToggle }: Props) {
  return (
    <button
      type="button"
      role="checkbox"
      aria-checked={checked}
      aria-label={name}
      disabled={disabled}
      className="frow"
      style={indent > 0 ? { paddingLeft: 6 + indent * 14 } : undefined}
      onClick={onToggle}
    >
      <span className="frow-check" aria-hidden="true">{checked ? "✓" : ""}</span>
      <span className="frow-name" aria-hidden="true">{text ?? name}</span>
      {count !== undefined && <span className="frow-count" aria-hidden="true">{count}</span>}
    </button>
  );
}
