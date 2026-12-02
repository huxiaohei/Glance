import { useRef } from "react";

interface Props {
  label: string;
  min: number;
  max: number;
  step?: number;
  value: number;
  /** 拖动中的每一步（只更新显示）。 */
  onChange(v: number): void;
  /** 松手、键盘抬起或失焦时、且值有改动才调用一次：这才是触发查询的时机。 */
  onCommit(v: number): void;
}

/** 滑块：拖动中不提交，免得每个像素都重跑一次查询。 */
export default function Slider({ label, min, max, step = 1, value, onChange, onCommit }: Props) {
  const pending = useRef<number | null>(null);
  const commit = () => {
    const v = pending.current;
    pending.current = null;
    if (v !== null) onCommit(v);
  };
  return (
    <input
      type="range"
      className="slider"
      aria-label={label}
      min={min}
      max={max}
      step={step}
      value={value}
      onChange={(e) => {
        const v = Number(e.target.value);
        pending.current = v;
        onChange(v);
      }}
      onPointerUp={commit}
      onKeyUp={commit}
      onBlur={commit}
    />
  );
}
