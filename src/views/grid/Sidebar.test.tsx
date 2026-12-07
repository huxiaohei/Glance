// @vitest-environment jsdom
import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../../ipc/api");
vi.mock("../../app/openFolder", () => ({ openFolder: vi.fn(async () => null) }));
vi.mock("../../app/nativeMenu", () => ({ popup: vi.fn(async () => {}) }));

import { openFolder } from "../../app/openFolder";
import { popup } from "../../app/nativeMenu";
import { setLanguage, t } from "../../i18n";
import { libraryAdd, libraryOpenInbox, libraryRemove, librarySetDefault } from "../../ipc/api";
import type { LibraryInfo } from "../../ipc/types";
import { useCatalog } from "../../stores/catalog";
import { useCollector } from "../../stores/collector";
import { useLibrary } from "../../stores/library";
import { useListView } from "../../stores/listView";
import Sidebar from "./Sidebar";

const lib = (o: Partial<LibraryInfo>): LibraryInfo => ({ id: 1, name: "参考", path: "/r/参考", count: 2341, state: "ready", isDefault: true, thumbs: [], ...o });

beforeEach(() => {
  setLanguage("zh-CN");
  vi.clearAllMocks();
  vi.mocked(libraryAdd).mockResolvedValue(lib({}));
  vi.mocked(libraryRemove).mockResolvedValue(3);
  useLibrary.setState({ libraries: [], rootLibs: [] });
  useCollector.setState({ inbox: 0 });
  vi.mocked(libraryOpenInbox).mockResolvedValue(true);
  useListView.setState({ treeVisible: true, sidebarCollapsed: { libraries: false, smart: false, tags: false, tree: false } });
});
afterEach(() => useLibrary.setState({ libraries: [], rootLibs: [] }));

describe("Sidebar", () => {
  it("两段：素材库在目录树之上；目录树行仍带 data-drop-dir", () => {
    const { container } = render(<Sidebar nodes={[{ dir: "a", name: "a", depth: 0, count: 1, total: 1 }]} total={1} />);
    const titles = [...container.querySelectorAll(".sidebar-title")].map((e) => e.textContent);
    expect(titles).toEqual([t("sidebar.libraries"), t("tree.title")]);
    expect(container.querySelector('[data-drop-dir="a"]')).not.toBeNull();
    expect(container.querySelector(".dir-tree-list")).not.toBeNull();
  });

  it("搜索会话里没有素材库：不出现“＋ 设为素材库”行", () => {
    useCatalog.setState({ root: { generation: 2, kind: "search", path: "", name: "s", recursive: true, focus: null } });
    try {
      render(<Sidebar nodes={[]} total={0} />);
      expect(screen.queryByRole("button", { name: t("sidebar.addLibrary") })).toBeNull();
    } finally {
      useCatalog.getState().reset();
    }
  });

  it("隐藏目录树（treeVisible 为假）时整个侧栏不出现", () => {
    useListView.setState({ treeVisible: false });
    const { container } = render(<Sidebar nodes={[]} total={0} />);
    expect(container.querySelector(".dir-tree")).toBeNull();
  });

  it("没有素材库：只有一行“＋ 设为素材库”，点击调用 libraryAdd({kind:'root'})", async () => {
    render(<Sidebar nodes={[]} total={0} />);
    const btn = screen.getByRole("button", { name: t("sidebar.addLibrary") });
    await act(async () => void fireEvent.click(btn));
    expect(libraryAdd).toHaveBeenCalledWith({ kind: "root" });
  });

  it("每项显示名字与张数；点一下打开它；当前根所在的库高亮", async () => {
    useLibrary.setState({ libraries: [lib({}), lib({ id: 2, name: "UI", path: "/r/UI", count: 860, isDefault: false })], rootLibs: [{ id: 2, rel: "" }] });
    const { container } = render(<Sidebar nodes={[]} total={0} />);
    const rows = [...container.querySelectorAll(".lib-item")];
    expect(rows.map((r) => r.querySelector(".dir-name")?.textContent)).toEqual(["参考", "UI"]);
    expect(rows[0].querySelector(".dir-count")?.textContent).toBe("2341");
    expect(rows[1].classList.contains("dir-item-active")).toBe(true);
    expect(rows[0].classList.contains("dir-item-active")).toBe(false);
    await act(async () => void fireEvent.click(rows[0]));
    expect(openFolder).toHaveBeenCalledWith("/r/参考");
  });

  it("只打开了素材库的上级（rel 非空）：不高亮", () => {
    useLibrary.setState({ libraries: [lib({})], rootLibs: [{ id: 1, rel: "参考" }] });
    const { container } = render(<Sidebar nodes={[]} total={0} />);
    expect(container.querySelector(".lib-item.dir-item-active")).toBeNull();
  });

  it("离线库：aria-disabled、点击不打开，有“移除”按钮", async () => {
    useLibrary.setState({ libraries: [lib({ state: "offline" })] });
    const { container } = render(<Sidebar nodes={[]} total={0} />);
    const row = container.querySelector(".lib-item")!;
    expect(row.getAttribute("aria-disabled")).toBe("true");
    await act(async () => void fireEvent.click(row));
    expect(openFolder).not.toHaveBeenCalled();
    const remove = screen.getByRole("button", { name: t("sidebar.removeOffline", { name: "参考" }) });
    await act(async () => void fireEvent.click(remove));
    expect(libraryRemove).toHaveBeenCalledWith(1);
  });

  it("右键：查找重复图片 / 设为默认 / 移除素材库", async () => {
    useLibrary.setState({ libraries: [lib({ isDefault: false })] });
    const { container } = render(<Sidebar nodes={[]} total={0} />);
    await act(async () => void fireEvent.contextMenu(container.querySelector(".lib-item")!));
    const nodes = vi.mocked(popup).mock.calls[0][0];
    const labels = nodes.map((n) => (n.kind === "item" ? n.label : "|"));
    expect(labels).toEqual([t("menu.findDuplicates"), t("menu.setDefaultLibrary"), t("menu.removeLibrary")]);
    const [, setDef, remove] = nodes as Array<{ kind: "item"; run(): void; enabled: boolean }>;
    expect(setDef.enabled).toBe(true);
    await act(async () => setDef.run());
    expect(librarySetDefault).toHaveBeenCalledWith(1);
    await act(async () => remove.run());
    expect(libraryRemove).toHaveBeenCalledWith(1);
  });

  it("目录树的行上右键：弹出“设为素材库”，作用于那个目录", async () => {
    const { container } = render(<Sidebar nodes={[{ dir: "a/b", name: "b", depth: 1, count: 1, total: 1 }]} total={1} />);
    await act(async () => void fireEvent.contextMenu(container.querySelector('[data-drop-dir="a/b"]')!));
    const nodes = vi.mocked(popup).mock.calls[0][0];
    expect(nodes.map((n) => (n.kind === "item" ? n.label : "|"))).toEqual([
      t("menu.dir.newChild"), t("menu.dir.rename"), t("menu.dir.trash"), "|", t("annot.makeLibrary"),
    ]);
    await act(async () => (nodes[4] as { run(): void }).run());
    expect(libraryAdd).toHaveBeenCalledWith({ kind: "dir", rel: "a/b" });
  });

  it("折叠记进 listView：素材库一段收起后行不渲染，目录树一段收起后列表不渲染", () => {
    useLibrary.setState({ libraries: [lib({})] });
    const { container } = render(<Sidebar nodes={[]} total={0} />);
    const [libHead, treeHead] = [...container.querySelectorAll<HTMLButtonElement>(".sidebar-title")];
    expect(libHead.getAttribute("aria-expanded")).toBe("true");
    act(() => void fireEvent.click(libHead));
    expect(useListView.getState().sidebarCollapsed).toEqual({ libraries: true, smart: false, tags: false, tree: false });
    expect(container.querySelector(".lib-item")).toBeNull();
    expect(libHead.getAttribute("aria-expanded")).toBe("false");
    act(() => void fireEvent.click(treeHead));
    expect(useListView.getState().sidebarCollapsed).toEqual({ libraries: true, smart: false, tags: false, tree: true });
    expect(container.querySelector(".dir-tree-list")).toBeNull();
  });

  describe("收集箱行", () => {
    const inboxRow = (c: HTMLElement) => c.querySelector<HTMLElement>(".lib-inbox");

    it("有默认库：最上面一行“收集箱”，计数 > 0 显示数字与蓝点", () => {
      useLibrary.setState({ libraries: [lib({})] });
      useCollector.setState({ inbox: 3 });
      const { container } = render(<Sidebar nodes={[]} total={0} />);
      const first = container.querySelector(".lib-list")!.firstElementChild!;
      expect(first.querySelector(".lib-inbox")).not.toBeNull();
      expect(inboxRow(container)!.querySelector(".dir-name")!.textContent).toBe(t("sidebar.inbox"));
      expect(inboxRow(container)!.querySelector(".dir-count")!.textContent).toBe("3");
      expect(inboxRow(container)!.querySelector(".lib-inbox-dot")).not.toBeNull();
    });

    it("计数为 0 时没有数字", () => {
      useLibrary.setState({ libraries: [lib({})] });
      const { container } = render(<Sidebar nodes={[]} total={0} />);
      expect(inboxRow(container)).not.toBeNull();
      expect(inboxRow(container)!.querySelector(".dir-count")).toBeNull();
    });

    it("没有默认库时没有这一行", () => {
      useLibrary.setState({ libraries: [lib({ isDefault: false })] });
      const { container } = render(<Sidebar nodes={[]} total={0} />);
      expect(inboxRow(container)).toBeNull();
    });

    it("点击调 libraryOpenInbox，计数清零", async () => {
      useLibrary.setState({ libraries: [lib({})] });
      useCollector.setState({ inbox: 3 });
      const { container } = render(<Sidebar nodes={[]} total={0} />);
      await act(async () => void fireEvent.click(inboxRow(container)!));
      expect(libraryOpenInbox).toHaveBeenCalled();
      expect(useCollector.getState().inbox).toBe(0);
    });
  });
});
