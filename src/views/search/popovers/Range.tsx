import CommitInput from "../CommitInput";

interface Props {
  minLabel: string;
  maxLabel: string;
  value: [number | null, number | null] | undefined;
  /** 显示换算：存的值 → 输入框里的数；与 fromDisplay 互逆。 */
  toDisplay?(n: number): number;
  fromDisplay?(n: number): number;
  onCommit(r: [number | null, number | null]): void;
}

const parse = (text: string, from: (n: number) => number): number | null | undefined => {
  const s = text.trim();
  if (s === "") return null;
  const n = Number(s);
  return Number.isFinite(n) && n >= 0 ? from(n) : undefined;
};

/** 上下限两个数字输入：失焦或回车提交；无效输入还原，留空表示不限。 */
export default function Range({ minLabel, maxLabel, value, toDisplay = (n) => n, fromDisplay = Math.round, onCommit }: Props) {
  const [lo, hi] = value ?? [null, null];
  const show = (n: number | null) => (n === null ? "" : String(toDisplay(n)));
  const commit = (idx: 0 | 1) => (text: string) => {
    const v = parse(text, fromDisplay);
    if (v === undefined) return;
    onCommit(idx === 0 ? [v, hi] : [lo, v]);
  };
  return (
    <span className="fp-range">
      <CommitInput label={minLabel} type="text" value={show(lo)} onCommit={commit(0)} />
      <span aria-hidden="true">–</span>
      <CommitInput label={maxLabel} type="text" value={show(hi)} onCommit={commit(1)} />
    </span>
  );
}
