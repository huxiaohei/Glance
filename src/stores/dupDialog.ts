import { create } from "zustand";
import type { LibraryId } from "../ipc/types";

/** 查重对话框：选“完全相同 / 几乎相同”。lib 为要查的素材库，null 表示没打开。 */
export const useDupDialog = create<{ lib: { id: LibraryId; name: string } | null }>(() => ({ lib: null }));

export function openDupDialog(lib: { id: LibraryId; name: string }): void {
  useDupDialog.setState({ lib });
}

export function closeDupDialog(): void {
  if (useDupDialog.getState().lib !== null) useDupDialog.setState({ lib: null });
}
