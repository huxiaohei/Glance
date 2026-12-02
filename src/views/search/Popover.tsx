import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";

const MARGIN = 8;

interface Props {
  label: string;
  anchor: { x: number; y: number };
  onClose(): void;
  children: ReactNode;
}

/**
 * 筛选弹层的外壳（设计 10.2）：fixed 定位、夹在窗口内 8 px；点外面（捕获阶段 pointerdown）或 Esc 关闭。
 * 点在胶囊上不算“外面”：由胶囊自己决定收起还是换成另一个弹层。弹层里的按键不交给全局快捷键。
 */
export default function Popover({ label, anchor, onClose, children }: Props) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState(anchor);

  // 夹在窗口内：挂载、内容变大小（选项异步到达）、窗口缩放时都重算
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const clamp = () => {
      const x = Math.max(MARGIN, Math.min(anchor.x, window.innerWidth - el.offsetWidth - MARGIN));
      const y = Math.max(MARGIN, Math.min(anchor.y, window.innerHeight - el.offsetHeight - MARGIN));
      setPos((p) => (p.x === x && p.y === y ? p : { x, y }));
    };
    clamp();
    window.addEventListener("resize", clamp);
    const ro = typeof ResizeObserver === "function" ? new ResizeObserver(clamp) : null;
    ro?.observe(el);
    return () => {
      window.removeEventListener("resize", clamp);
      ro?.disconnect();
    };
  }, [anchor]);

  useEffect(() => {
    const onDown = (e: PointerEvent) => {
      const target = e.target as Element | null;
      if (ref.current?.contains(target as Node) || target?.closest?.(".fchip")) return;
      onClose();
    };
    document.addEventListener("pointerdown", onDown, true);
    return () => document.removeEventListener("pointerdown", onDown, true);
  }, [onClose]);

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    e.stopPropagation();
    if (e.key === "Escape") {
      e.preventDefault();
      onClose();
    }
  };

  return (
    <div ref={ref} className="filter-popover" role="dialog" aria-label={label} style={{ left: pos.x, top: pos.y }} onKeyDown={onKeyDown}>
      {children}
    </div>
  );
}
