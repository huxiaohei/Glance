import { useEffect, useRef, useState } from "react";
import { dirErrorText } from "../../app/dirOps";
import type { FsErrorCode } from "../../ipc/types";

interface Props {
  initial: string;
  depth: number;
  /** 出错时返回错误码（就地显示、保持编辑）；成功返回 null（由调用方收起编辑行）。 */
  onCommit(name: string): Promise<FsErrorCode | null>;
  onCancel(): void;
  /** 错误是目录守卫类时，用它说明原因（改名的目录或新建的父目录） */
  errorDir?: string;
}

/** 目录树里的原地编辑行：自动聚焦并全选，Enter 提交、Esc 取消，失焦时非空提交、为空取消。 */
export default function DirEditRow({ initial, depth, onCommit, onCancel, errorDir = "" }: Props) {
  const [value, setValue] = useState(initial);
  const [error, setError] = useState<string | null>(null);
  const ref = useRef<HTMLInputElement>(null);
  const busy = useRef(false);
  const closed = useRef(false);

  useEffect(() => {
    ref.current?.focus();
    ref.current?.select();
  }, []);

  const commit = async () => {
    const name = value.trim();
    if (closed.current || busy.current) return;
    if (name === "") {
      closed.current = true;
      onCancel();
      return;
    }
    busy.current = true;
    const code = await onCommit(name);
    busy.current = false;
    if (code === null) {
      closed.current = true;
      return;
    }
    setError(dirErrorText(code, errorDir));
    ref.current?.focus();
  };
  const cancel = () => {
    if (closed.current) return;
    closed.current = true;
    onCancel();
  };

  return (
    <div className="dir-edit" style={{ paddingLeft: `calc(var(--sidebar-indent) + ${depth * 16}px)` }}>
      <input
        ref={ref}
        className="dir-edit-input"
        value={value}
        aria-invalid={error !== null}
        onChange={(e) => {
          setValue(e.target.value);
          setError(null);
        }}
        onKeyDown={(e) => {
          if (e.nativeEvent.isComposing || e.keyCode === 229) return;
          if (e.key === "Enter") {
            e.preventDefault();
            void commit();
          } else if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            cancel();
          }
        }}
        onBlur={() => {
          // 出过错再失焦：不再自动重试，直接放弃
          if (error !== null) cancel();
          else void commit();
        }}
      />
      {error !== null && <div className="dir-edit-error" role="alert">{error}</div>}
    </div>
  );
}
