import { useRef, type KeyboardEvent } from "react";
import { create } from "zustand";
import { t } from "../../i18n";
import { useModalFocus } from "./useModalFocus";
import "./prompt.css";

interface ConfirmState {
  title: string;
  body: string;
  confirm: string;
  resolve: (ok: boolean) => void;
}

const useConfirm = create<{ current: ConfirmState | null }>(() => ({ current: null }));

function close(ok: boolean): void {
  const cur = useConfirm.getState().current;
  if (!cur) return;
  useConfirm.setState({ current: null });
  cur.resolve(ok);
}

/** 确认对话框是否正在显示（全局快捷键据此让路，同名称输入框）。 */
export function isConfirmPromptOpen(): boolean {
  return useConfirm.getState().current !== null;
}

/** 弹出确认对话框；确定返回 true，取消 / Esc / 点外面返回 false。同一时间只有一个：再次调用会以 false 结束上一个。 */
export function askConfirm(opts: { title: string; body: string; confirm: string }): Promise<boolean> {
  useConfirm.getState().current?.resolve(false);
  return new Promise((resolve) => useConfirm.setState({ current: { ...opts, resolve } }));
}

/** 默认焦点在“取消”上（删除这类动作不让回车直接确认）。 */
export default function ConfirmPrompt() {
  const cur = useConfirm((s) => s.current);
  const box = useRef<HTMLDivElement>(null);
  useModalFocus(box, cur !== null);
  if (!cur) return null;

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key !== "Escape") return;
    e.preventDefault();
    e.stopPropagation();
    close(false);
  };

  return (
    <div className="prompt-backdrop" onClick={() => close(false)}>
      <div
        ref={box}
        className="prompt-panel"
        role="dialog"
        aria-modal="true"
        aria-label={cur.title}
        tabIndex={-1}
        onClick={(e) => e.stopPropagation()}
        onKeyDown={onKeyDown}
      >
        <h2 className="prompt-title">{cur.title}</h2>
        <p className="prompt-body">{cur.body}</p>
        <div className="prompt-actions">
          <button type="button" onClick={() => close(false)}>{t("prompt.cancel")}</button>
          <button type="button" className="prompt-confirm" onClick={() => close(true)}>{cur.confirm}</button>
        </div>
      </div>
    </div>
  );
}
