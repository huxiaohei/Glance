import { t } from "../../i18n";

interface Props {
  label: string;
  /** 生效的条件：蓝底，带 ✕；否则是虚线的“＋ X”。 */
  active: boolean;
  /** 颜色胶囊的色点（CSS background）。 */
  color?: string;
  open?: boolean;
  disabled?: boolean;
  onOpen(el: HTMLElement): void;
  onRemove?(): void;
}

/** 筛选条里的一枚条件胶囊。 */
export default function Chip({ label, active, color, open, disabled, onOpen, onRemove }: Props) {
  if (!active) {
    return (
      <button type="button" className="fchip off" disabled={disabled} aria-expanded={open} onClick={(e) => onOpen(e.currentTarget)}>
        {label}
      </button>
    );
  }
  return (
    <span className="fchip on">
      <button type="button" className="fchip-main" aria-expanded={open} onClick={(e) => onOpen(e.currentTarget)}>
        {color && <span className="fchip-dot" style={{ background: color }} aria-hidden="true" />}
        {label}
      </button>
      <button type="button" className="fchip-x" aria-label={t("filter.remove")} onClick={onRemove}>✕</button>
    </span>
  );
}
