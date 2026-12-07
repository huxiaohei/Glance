// @vitest-environment jsdom
import { act, fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../ipc/api");
vi.mock("./searchActions", () => ({ openSmartFolder: vi.fn(async () => {}), clearSearch: vi.fn(async () => {}) }));

import { smartDelete, smartRename, smartSave, smartUpdate } from "../ipc/api";
import { t } from "../i18n";
import type { SearchQuery } from "../ipc/types";
import { useCatalog } from "../stores/catalog";
import { useLibrary } from "../stores/library";
import { useSearch } from "../stores/search";
import { useSmart } from "../stores/smart";
import { useToast } from "../stores/toast";
import ConfirmPrompt from "../views/common/ConfirmPrompt";
import NamePrompt from "../views/common/NamePrompt";
import { openSmartFolder } from "./searchActions";
import { deleteSmart, renameSmart, saveSmart, updateSmart } from "./smartActions";

const Q: SearchQuery = { text: "猫", scope: { kind: "folder" } };
const flush = () => act(async () => { await Promise.resolve(); });

beforeEach(() => {
  vi.clearAllMocks();
  useSearch.getState().reset();
  useSmart.setState({ items: [{ id: 4, name: "封面", query: Q }], counts: new Map() });
  useCatalog.setState({ root: { generation: 1, kind: "folder", path: "/r/参考/角", name: "角", recursive: true, focus: null } });
  useLibrary.setState({ libraries: [{ id: 7, name: "参考", path: "/r/参考", count: 1, state: "ready", isDefault: true, thumbs: [] }], rootLibs: [{ id: 7, rel: "" }] });
  vi.mocked(smartSave).mockResolvedValue({ id: 9, name: "新", query: Q });
  vi.mocked(smartUpdate).mockResolvedValue();
  vi.mocked(smartRename).mockResolvedValue();
  vi.mocked(smartDelete).mockResolvedValue();
});

describe("保存 / 更新", () => {
  it("保存：弹名字对话框，库根下的文件夹范围换成 lib + dir，保存后记为正在编辑", async () => {
    render(<NamePrompt />);
    act(() => useSearch.getState().setQuery(Q));
    let done!: Promise<void>;
    act(() => { done = saveSmart(); });
    fireEvent.change(screen.getByRole("textbox"), { target: { value: " 我的猫 " } });
    fireEvent.click(screen.getByRole("button", { name: t("smart.save") }));
    await act(async () => { await done; });
    expect(smartSave).toHaveBeenCalledWith(" 我的猫 ".trim(), { text: "猫", scope: { kind: "lib", id: 7, dir: "角" } });
    expect(useSearch.getState().editingSmart).toBe(9);
  });

  it("取消名字对话框：不保存", async () => {
    render(<NamePrompt />);
    act(() => useSearch.getState().setQuery(Q));
    let done!: Promise<void>;
    act(() => { done = saveSmart(); });
    fireEvent.click(screen.getByRole("button", { name: t("prompt.cancel") }));
    await act(async () => { await done; });
    expect(smartSave).not.toHaveBeenCalled();
  });

  it("根不在库里且范围是文件夹：什么也不做", async () => {
    useLibrary.setState({ rootLibs: [] });
    act(() => useSearch.getState().setQuery(Q));
    await saveSmart();
    expect(smartSave).not.toHaveBeenCalled();
  });

  it("带相似条件：保存与更新都什么也不做", async () => {
    act(() => {
      useSearch.getState().setQuery({ text: "", scope: { kind: "all" }, similar: { id: 3, label: "a.png" } });
      useSearch.getState().setEditingSmart(4);
    });
    await saveSmart();
    await updateSmart();
    expect(smartSave).not.toHaveBeenCalled();
    expect(smartUpdate).not.toHaveBeenCalled();
  });

  it("更新：用当前查询调 smartUpdate(editingSmart, …)", async () => {
    act(() => {
      useSearch.getState().setQuery({ text: "狗", scope: { kind: "all" } });
      useSearch.getState().setEditingSmart(4);
    });
    await updateSmart();
    expect(smartUpdate).toHaveBeenCalledWith(4, { text: "狗", scope: { kind: "all" } });
  });
});

describe("改名与删除", () => {
  it("改名：名字对话框，调 smartRename", async () => {
    render(<NamePrompt />);
    let done!: Promise<void>;
    act(() => { done = renameSmart({ id: 4, name: "封面", query: Q }); });
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "头图" } });
    fireEvent.click(screen.getByRole("button", { name: t("smart.rename") }));
    await act(async () => { await done; });
    expect(smartRename).toHaveBeenCalledWith(4, "头图");
  });

  it("删除：先弹确认，确认后调 smartDelete；取消不调", async () => {
    render(<ConfirmPrompt />);
    let done!: Promise<void>;
    act(() => { done = deleteSmart({ id: 4, name: "封面", query: Q }); });
    expect(screen.getByRole("dialog")).toBeTruthy();
    expect(smartDelete).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: t("prompt.cancel") }));
    await act(async () => { await done; });
    expect(smartDelete).not.toHaveBeenCalled();

    act(() => { done = deleteSmart({ id: 4, name: "封面", query: Q }); });
    fireEvent.click(screen.getByRole("button", { name: t("smart.delete") }));
    await act(async () => { await done; });
    expect(smartDelete).toHaveBeenCalledWith(4);
  });

  it("删除的正是正在编辑的那个：编辑状态清掉", async () => {
    render(<ConfirmPrompt />);
    act(() => useSearch.getState().setEditingSmart(4));
    let done!: Promise<void>;
    act(() => { done = deleteSmart({ id: 4, name: "封面", query: Q }); });
    fireEvent.click(screen.getByRole("button", { name: t("smart.delete") }));
    await act(async () => { await done; });
    await flush();
    expect(useSearch.getState().editingSmart).toBeNull();
  });
});

describe("打开", () => {
  it("openSmartFolder 被调用时带着条目", async () => {
    const { editSmart } = await import("./smartActions");
    await editSmart({ id: 4, name: "封面", query: Q });
    expect(openSmartFolder).toHaveBeenCalledWith(expect.objectContaining({ id: 4 }));
    expect(useSearch.getState().barOpen).toBe(true);
  });

  it("所在库已不在（missing）：编辑条件只提示，不打开", async () => {
    const { editSmart } = await import("./smartActions");
    await editSmart({ id: 4, name: "封面", query: Q, missing: true });
    expect(openSmartFolder).not.toHaveBeenCalled();
    expect(useToast.getState().current?.text).toBe(t("smart.missing"));
  });
});

describe("名字不合格", () => {
  it("保存被后端以 badName 拒绝：提示名字长度", async () => {
    vi.mocked(smartSave).mockRejectedValue("badName");
    render(<NamePrompt />);
    act(() => useSearch.getState().setQuery(Q));
    let done!: Promise<void>;
    act(() => { done = saveSmart(); });
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "x".repeat(65) } });
    fireEvent.click(screen.getByRole("button", { name: t("smart.save") }));
    await act(async () => { await done; });
    expect(useToast.getState().current?.text).toBe(t("smart.badName"));
  });

  it("改名被拒绝：同样提示", async () => {
    vi.mocked(smartRename).mockRejectedValue("badName");
    render(<NamePrompt />);
    let done!: Promise<void>;
    act(() => { done = renameSmart({ id: 4, name: "封面", query: Q }); });
    fireEvent.change(screen.getByRole("textbox"), { target: { value: "x".repeat(65) } });
    fireEvent.click(screen.getByRole("button", { name: t("smart.rename") }));
    await act(async () => { await done; });
    expect(useToast.getState().current?.text).toBe(t("smart.badName"));
  });
});
