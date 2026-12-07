// @vitest-environment jsdom
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../../ipc/api");
vi.mock("../../app/fileOps", async (importOriginal) => {
  const real = await importOriginal<typeof import("../../app/fileOps")>();
  return { ...real, pickDirectory: vi.fn() };
});

import { pickDirectory } from "../../app/fileOps";
import { setLanguage, t } from "../../i18n";
import { libraryAdd, libraryInbox, libraryRemove, librarySetDefault, librarySetInbox } from "../../ipc/api";
import type { LibraryInfo } from "../../ipc/types";
import { useLibrary } from "../../stores/library";
import { useSettings } from "../../stores/settings";
import { useTagManager } from "../../stores/tagManager";
import LibrarySettings from "./LibrarySettings";

const lib = (o: Partial<LibraryInfo>): LibraryInfo => ({ id: 1, name: "参考", path: "/r/参考", count: 2341, state: "ready", isDefault: true, thumbs: [], ...o });

beforeEach(() => {
  setLanguage("zh-CN");
  vi.clearAllMocks();
  vi.mocked(libraryInbox).mockResolvedValue("收集箱");
  vi.mocked(libraryRemove).mockResolvedValue(4);
  useLibrary.setState({ libraries: [lib({}), lib({ id: 2, name: "旧盘", path: "/v/旧盘", count: null, state: "offline", isDefault: false })] });
  useSettings.setState({ open: true });
  useTagManager.setState({ open: false });
});
afterEach(() => useLibrary.setState({ libraries: [] }));

const rows = (c: HTMLElement) => [...c.querySelectorAll<HTMLElement>(".settings-lib")];

describe("LibrarySettings", () => {
  it("列表：名字、路径、张数、默认标记；默认的那项没有“设为默认”", async () => {
    const { container } = render(<LibrarySettings />);
    await act(async () => {});
    const [a, b] = rows(container);
    expect(a.textContent).toContain("参考");
    expect(a.textContent).toContain("/r/参考");
    expect(a.textContent).toContain(t("settings.library.count", { n: 2341 }));
    expect(a.textContent).toContain(t("settings.library.default"));
    expect(a.querySelector("button[data-act=default]")).toBeNull();
    expect(b.textContent).toContain(t("settings.library.offline"));
    expect(b.querySelector("button[data-act=default]")).not.toBeNull();
  });

  it("设为默认、移除", async () => {
    const { container } = render(<LibrarySettings />);
    await act(async () => {});
    const b = rows(container)[1];
    await act(async () => void fireEvent.click(b.querySelector("button[data-act=default]")!));
    expect(librarySetDefault).toHaveBeenCalledWith(2);
    await act(async () => void fireEvent.click(b.querySelector("button[data-act=remove]")!));
    expect(libraryRemove).toHaveBeenCalledWith(2);
  });

  it("没有素材库时显示一行说明", async () => {
    useLibrary.setState({ libraries: [] });
    render(<LibrarySettings />);
    await act(async () => {});
    expect(screen.getByText(t("settings.library.empty"))).toBeTruthy();
  });

  it("添加素材库…：系统对话框选目录后按 path 登记", async () => {
    vi.mocked(pickDirectory).mockResolvedValue("/x/新库");
    vi.mocked(libraryAdd).mockResolvedValue(lib({ id: 3, name: "新库" }));
    render(<LibrarySettings />);
    await act(async () => void fireEvent.click(screen.getByRole("button", { name: t("settings.library.add") })));
    expect(libraryAdd).toHaveBeenCalledWith({ kind: "path", path: "/x/新库" });
  });

  it("收集箱名字：读出当前值；失焦保存；不合法时显示错误、保留输入", async () => {
    render(<LibrarySettings />);
    const input = (await screen.findByDisplayValue("收集箱")) as HTMLInputElement;
    expect(input.id).toBe("settings-inbox");
    vi.mocked(librarySetInbox).mockResolvedValue("素材收件");
    fireEvent.change(input, { target: { value: " 素材收件 " } });
    await act(async () => void fireEvent.blur(input));
    expect(librarySetInbox).toHaveBeenCalledWith(" 素材收件 ");
    await waitFor(() => expect(input.value).toBe("素材收件"));

    vi.mocked(librarySetInbox).mockRejectedValue({ code: "invalidName" });
    fireEvent.change(input, { target: { value: "a/b" } });
    await act(async () => void fireEvent.keyDown(input, { key: "Enter" }));
    expect(screen.getByRole("alert").textContent).toBe(t("library.err.invalidName"));
    expect(input.value).toBe("a/b");
  });

  it("回车提交后紧跟的失焦不再提交；打字时清掉错误", async () => {
    vi.mocked(librarySetInbox).mockRejectedValue({ code: "invalidName" });
    render(<LibrarySettings />);
    const input = (await screen.findByDisplayValue("收集箱")) as HTMLInputElement;
    fireEvent.change(input, { target: { value: "a/b" } });
    await act(async () => void fireEvent.keyDown(input, { key: "Enter" }));
    await act(async () => void fireEvent.blur(input));
    expect(librarySetInbox).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("alert")).toBeTruthy();
    fireEvent.change(input, { target: { value: "a/bc" } });
    expect(screen.queryByRole("alert")).toBeNull();

    vi.mocked(librarySetInbox).mockReset();
    vi.mocked(librarySetInbox).mockResolvedValue("好名字");
    fireEvent.change(input, { target: { value: "好名字" } });
    await act(async () => void fireEvent.keyDown(input, { key: "Enter" }));
    await act(async () => void fireEvent.blur(input));
    expect(librarySetInbox).toHaveBeenCalledTimes(1);
  });

  it("名字没变不保存", async () => {
    render(<LibrarySettings />);
    const input = await screen.findByDisplayValue("收集箱");
    await act(async () => void fireEvent.blur(input));
    expect(librarySetInbox).not.toHaveBeenCalled();
  });

  it("管理标签…：关闭设置并打开标签管理面板", async () => {
    render(<LibrarySettings />);
    await act(async () => void fireEvent.click(screen.getByRole("button", { name: t("settings.library.manageTags") })));
    expect(useSettings.getState().open).toBe(false);
    expect(useTagManager.getState().open).toBe(true);
  });
});
