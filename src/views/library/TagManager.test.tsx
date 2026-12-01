// @vitest-environment jsdom
import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../../ipc/api");

import { setLanguage, t } from "../../i18n";
import { tagDelete, tagRename, tagsList } from "../../ipc/api";
import type { TagInfo } from "../../ipc/types";
import { useLibrary } from "../../stores/library";
import { useTagManager } from "../../stores/tagManager";
import TagManager from "./TagManager";
import { registerCommands } from "../../app/commands";
import { handleKeyDown } from "../../app/useKeyboard";

const TAGS: TagInfo[] = [
  { name: "角色", count: 412, depth: 0 },
  { name: "角色/女性", count: 120, depth: 1 },
  { name: "UI", count: 255, depth: 0 },
];

beforeEach(() => {
  setLanguage("zh-CN");
  vi.clearAllMocks();
  vi.mocked(tagsList).mockResolvedValue(TAGS);
  vi.mocked(tagRename).mockResolvedValue({ token: 1, snapshot: 1, done: 3, skipped: [] });
  vi.mocked(tagDelete).mockResolvedValue({ token: 2, snapshot: 2, done: 5, skipped: [] });
  useLibrary.setState({ tags: TAGS });
  useTagManager.setState({ open: true });
});
afterEach(() => {
  useTagManager.setState({ open: false });
  useLibrary.setState({ tags: null });
});

const rowOf = (c: HTMLElement, name: string) => c.querySelector<HTMLElement>(`.tagm-row[data-tag="${name}"]`)!;

describe("TagManager", () => {
  it("关着时不渲染", () => {
    useTagManager.setState({ open: false });
    const { container } = render(<TagManager />);
    expect(container.querySelector(".tagm-panel")).toBeNull();
  });

  it("按 depth 缩进，显示末段名字与使用次数", () => {
    const { container } = render(<TagManager />);
    const top = rowOf(container, "角色");
    const child = rowOf(container, "角色/女性");
    expect(child.querySelector(".tagm-name")?.textContent).toBe("女性");
    expect(child.querySelector(".tagm-count")?.textContent).toBe("120");
    const pad = (el: HTMLElement) => parseInt(el.style.paddingLeft, 10);
    expect(pad(child)).toBeGreaterThan(pad(top));
  });

  it("缓存失效（tags 为 null）时向后端取", async () => {
    useLibrary.setState({ tags: null });
    const { container } = render(<TagManager />);
    await act(async () => {});
    expect(tagsList).toHaveBeenCalled();
    expect(rowOf(container, "UI")).not.toBeNull();
  });

  it("改名为已有标签时行内提示“将合并到 xxx”（不分大小写与全半角）；回车调用 tagRename", async () => {
    const { container } = render(<TagManager />);
    fireEvent.click(rowOf(container, "角色/女性").querySelector("button[data-act=rename]")!);
    const input = screen.getByLabelText(t("tagManager.renameLabel")) as HTMLInputElement;
    expect(input.value).toBe("角色/女性");
    fireEvent.change(input, { target: { value: "ｕｉ" } });
    expect(container.textContent).toContain(t("tagManager.mergeInto", { name: "UI" }));
    fireEvent.change(input, { target: { value: "人物" } });
    expect(container.textContent).not.toContain(t("tagManager.mergeInto", { name: "UI" }));
    await act(async () => void fireEvent.keyDown(input, { key: "Enter" }));
    expect(tagRename).toHaveBeenCalledWith("角色/女性", "人物");
    expect(screen.queryByLabelText(t("tagManager.renameLabel"))).toBeNull();
  });

  it("改成自己（只改大小写也算自己）不提示合并；Esc 取消不调用", async () => {
    const { container } = render(<TagManager />);
    fireEvent.click(rowOf(container, "UI").querySelector("button[data-act=rename]")!);
    const input = screen.getByLabelText(t("tagManager.renameLabel")) as HTMLInputElement;
    fireEvent.change(input, { target: { value: "ui" } });
    expect(container.textContent).not.toContain(t("tagManager.mergeInto", { name: "UI" }));
    fireEvent.keyDown(input, { key: "Escape" });
    expect(screen.queryByLabelText(t("tagManager.renameLabel"))).toBeNull();
    expect(tagRename).not.toHaveBeenCalled();
    expect(useTagManager.getState().open).toBe(true);
  });

  it("名字没变或为空：不调用", async () => {
    const { container } = render(<TagManager />);
    fireEvent.click(rowOf(container, "UI").querySelector("button[data-act=rename]")!);
    const input = screen.getByLabelText(t("tagManager.renameLabel")) as HTMLInputElement;
    await act(async () => void fireEvent.keyDown(input, { key: "Enter" }));
    fireEvent.click(rowOf(container, "UI").querySelector("button[data-act=rename]")!);
    const again = screen.getByLabelText(t("tagManager.renameLabel")) as HTMLInputElement;
    fireEvent.change(again, { target: { value: " / " } });
    await act(async () => void fireEvent.keyDown(again, { key: "Enter" }));
    expect(tagRename).not.toHaveBeenCalled();
  });

  it("删除调用 tagDelete", async () => {
    const { container } = render(<TagManager />);
    await act(async () => void fireEvent.click(rowOf(container, "UI").querySelector("button[data-act=delete]")!));
    expect(tagDelete).toHaveBeenCalledWith("UI");
  });

  it("没有标签时显示一行说明；Esc 关闭面板", () => {
    useLibrary.setState({ tags: [] });
    const { container } = render(<TagManager />);
    expect(container.textContent).toContain(t("tagManager.empty"));
    fireEvent.keyDown(container.querySelector(".tagm-panel")!, { key: "Escape" });
    expect(useTagManager.getState().open).toBe(false);
  });
});

describe("TagManager 与全局快捷键", () => {
  const del = vi.fn();
  const esc = vi.fn();
  let off = () => {};
  beforeEach(() => {
    del.mockClear();
    esc.mockClear();
    off = registerCommands([
      { id: "t.delete", title: "cmd.app.open", category: "cmd.cat.general", keys: ["Delete"], views: "all", run: del },
      { id: "t.esc", title: "cmd.app.open", category: "cmd.cat.general", keys: ["Escape"], views: "all", run: esc },
    ]);
    window.addEventListener("keydown", handleKeyDown);
  });
  afterEach(() => {
    off();
    window.removeEventListener("keydown", handleKeyDown);
  });

  it("改名提交后焦点回到这一行的“改名”；即使焦点掉到 body，Delete 也不执行命令，Esc 仍关闭面板", async () => {
    const { container } = render(<TagManager />);
    fireEvent.click(rowOf(container, "UI").querySelector("button[data-act=rename]")!);
    const input = screen.getByLabelText(t("tagManager.renameLabel")) as HTMLInputElement;
    fireEvent.change(input, { target: { value: "界面" } });
    await act(async () => void fireEvent.keyDown(input, { key: "Enter" }));
    expect(tagRename).toHaveBeenCalledWith("UI", "界面");
    expect(document.activeElement).toBe(rowOf(container, "UI").querySelector("button[data-act=rename]"));

    (document.activeElement as HTMLElement).blur();
    expect(document.activeElement).toBe(document.body);
    fireEvent.keyDown(document.body, { key: "Delete" });
    expect(del).not.toHaveBeenCalled();
    fireEvent.keyDown(document.body, { key: "Escape" });
    expect(esc).not.toHaveBeenCalled();
    expect(useTagManager.getState().open).toBe(false);
  });

  it("删除后行消失、焦点落空：焦点放回面板", async () => {
    const { container } = render(<TagManager />);
    const btn = rowOf(container, "UI").querySelector<HTMLButtonElement>("button[data-act=delete]")!;
    btn.focus();
    await act(async () => void fireEvent.click(btn));
    act(() => useLibrary.setState({ tags: TAGS.filter((x) => x.name !== "UI") }));
    expect(document.activeElement).toBe(container.querySelector(".tagm-panel"));
  });
});
