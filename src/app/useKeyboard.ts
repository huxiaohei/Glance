import { useEffect } from "react";
import { create } from "zustand";
import { activeView, findCommand, type Command } from "./commands";
import { useSettings } from "../stores/settings";
import { useTip } from "../stores/tip";
import { isConfirmPromptOpen } from "../views/common/ConfirmPrompt";
import { isPromptOpen } from "../views/common/NamePrompt";
import { closeConfirmOverwrite, isConfirmOverwriteOpen } from "../stores/confirmOverwrite";
import { IS_MAC } from "./keys";
import { useTagManager } from "../stores/tagManager";
import { useTagEditor } from "../stores/tagEditor";
import { useFilterUi } from "../stores/filterUi";
import { closeDupDialog, useDupDialog } from "../stores/dupDialog";

export const useHelp = create<{ open: boolean }>(() => ({ open: false }));

function isInInput(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null;
  if (!el || typeof el.tagName !== "string") return false;
  return /^(INPUT|TEXTAREA|SELECT)$/.test(el.tagName) || el.isContentEditable === true;
}

/** 正在按住的按住型命令（有 release 的命令）与按下它的键。 */
let held: { cmd: Command; key: string } | null = null;

/** 结束按住：调用 release。松开、按了别的键、窗口失焦时都走这里；没有按住时什么也不做。 */
export function releaseHeld(): void {
  const h = held;
  held = null;
  h?.cmd.release?.();
}

/** window 上的 keyup：松开的是按住型命令的那个键时结束按住。 */
export function handleKeyUp(e: KeyboardEvent): void {
  if (held && e.key === held.key) releaseHeld();
}

/**
 * window 上的 keydown 处理。优先级：名字对话框 > 覆盖确认 > 打赏面板 > 设置对话框 > 快捷键一览。
 * 设置对话框打开时只响应 Esc 与 app.settings（都是关闭它），其余按键不执行命令、原样放过
 * （下拉框里的方向键、空格、Tab 照常可用）。
 * 快捷键一览打开时只响应 help.shortcuts 与 Esc，其余全部拦下。
 * 标签管理面板、加标签弹层或筛选条的条件弹层打开时只响应 Esc（关闭它），其余不执行命令。
 * 按住 Cmd 或 Ctrl 的按键：对应已注册的命令时只拦下默认行为、不执行（免得 Mod+A 选中
 * 页面文字、Ctrl+R 刷新页面）；否则原样放过，留给 Cmd+Q、Cmd+W 等系统快捷键。
 */
export function handleKeyDown(e: KeyboardEvent): void {
  if (e.isComposing || e.key === "Process") return;
  // 按住型命令期间按了别的键：当作组合键的一部分，先结束按住
  if (held && e.key !== held.key) releaseHeld();
  // 名称输入框打开时不执行任何命令，也不拦默认行为（输入框里照常打字、复制粘贴）
  if (isPromptOpen() || isConfirmPromptOpen()) return;
  // 覆盖确认打开时只响应 Esc（关闭它）；回车、空格留给聚焦的按钮，Tab 留给焦点陷阱，其余拦下
  if (isConfirmOverwriteOpen()) {
    if (e.key === "Escape") closeConfirmOverwrite();
    if (e.key !== "Tab" && e.key !== "Enter" && e.key !== " ") e.preventDefault();
    return;
  }
  const inInput = isInInput(e.target);
  const view = activeView();
  // 打赏面板打开时只响应 Esc，其余按键全部拦下（Tab 留给焦点陷阱）
  if (useTip.getState().open) {
    if (e.key === "Escape") useTip.setState({ open: false });
    if (e.key !== "Tab" && e.key !== "Enter" && e.key !== " ") e.preventDefault();
    return;
  }
  // 标签管理面板与加标签弹层：面板里的按键已被它们自己拦下；到这里的是焦点掉出面板后的按键
  // （改名提交后输入框卸载、点按钮后焦点落到 body 等）。只认 Esc（关闭），其余不执行命令；
  // 带 Mod 的只拦已注册的命令，留给 Cmd+Q 等系统快捷键。
  const tagManagerOpen = useTagManager.getState().open;
  const filterOpen = useFilterUi.getState().open !== null;
  const dupOpen = useDupDialog.getState().lib !== null;
  if (tagManagerOpen || filterOpen || dupOpen || useTagEditor.getState().open !== null) {
    if (e.metaKey || e.ctrlKey) {
      if (findCommand(e, view, false, IS_MAC)) e.preventDefault();
      return;
    }
    if (e.key === "Escape") {
      if (dupOpen) closeDupDialog();
      else if (tagManagerOpen) useTagManager.getState().close();
      else if (filterOpen) useFilterUi.getState().close();
      else useTagEditor.getState().close();
    }
    // 查重对话框里回车、空格留给聚焦的按钮
    if (e.key !== "Tab" && !(dupOpen && (e.key === "Enter" || e.key === " "))) e.preventDefault();
    return;
  }
  if (useSettings.getState().open) {
    const cmd = findCommand(e, view, true, IS_MAC);
    if (e.key === "Escape" || cmd?.id === "app.settings") {
      e.preventDefault();
      useSettings.setState({ open: false });
      return;
    }
    if ((e.metaKey || e.ctrlKey) && findCommand(e, view, false, IS_MAC)) e.preventDefault();
    return;
  }
  if (useHelp.getState().open) {
    // 一览打开时焦点在输入框里，? 也要能关闭它：按不在输入框里查找
    const cmd = findCommand(e, view, false, IS_MAC);
    if (e.metaKey || e.ctrlKey) {
      if (cmd) e.preventDefault();
      return;
    }
    if (e.key === "Escape" || cmd?.id === "help.shortcuts") useHelp.setState({ open: false });
    e.preventDefault();
    return;
  }
  const cmd = findCommand(e, view, inInput, IS_MAC);
  if (!cmd) return;
  e.preventDefault();
  cmd.run({ shift: e.shiftKey, repeat: e.repeat });
  if (cmd.release && !e.repeat) held = { cmd, key: e.key };
}

export function useKeyboard(): void {
  useEffect(() => {
    window.addEventListener("keydown", handleKeyDown);
    window.addEventListener("keyup", handleKeyUp);
    window.addEventListener("blur", releaseHeld);
    return () => {
      window.removeEventListener("keydown", handleKeyDown);
      window.removeEventListener("keyup", handleKeyUp);
      window.removeEventListener("blur", releaseHeld);
      releaseHeld();
    };
  }, []);
}
