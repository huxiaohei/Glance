// @vitest-environment jsdom
import { act, fireEvent, render } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../../ipc/api");
vi.mock("../../app/nativeMenu", () => ({ popup: vi.fn(async () => {}) }));
vi.mock("../../app/dirOps", async (orig) => ({
  ...(await orig<typeof import("../../app/dirOps")>()),
  createDir: vi.fn(async () => null),
  renameDir: vi.fn(async () => null),
  openSubdir: vi.fn(async () => {}),
}));
vi.mock("../../app/fileOps", async (orig) => ({ ...(await orig<typeof import("../../app/fileOps")>()), transferTo: vi.fn(async () => {}) }));

import { createDir, openSubdir, renameDir } from "../../app/dirOps";
import { transferTo } from "../../app/fileOps";
import { fileCommands } from "../../app/fileCommands";
import { findCommand, registerCommands } from "../../app/commands";
import { t } from "../../i18n";
import { useCatalog } from "../../stores/catalog";
import { useDirEdit } from "../../stores/dirEdit";
import { useLibrary } from "../../stores/library";
import { useListView } from "../../stores/listView";
import { useSelection } from "../../stores/selection";
import DirTree from "./DirTree";

const nodes = [
  { dir: "a", name: "a", depth: 0, count: 1, total: 2 },
  { dir: "a/b", name: "b", depth: 1, count: 1, total: 1 },
  { dir: "c", name: "c", depth: 0, count: 0, total: 0 },
];
const setRoot = (recursive: boolean) =>
  useCatalog.setState({ root: { generation: 1, kind: "folder", path: "/r", name: "r", recursive, focus: null } });

beforeEach(() => {
  vi.clearAllMocks();
  useDirEdit.setState({ edit: null });
  useLibrary.setState({ rootLibs: [], rootInboxRel: null });
  useListView.setState({ dirFilter: null, sidebarCollapsed: { libraries: false, smart: false, tags: false, tree: false } });
  setRoot(true);
});

describe("DirTree 原地编辑", () => {
  it("点“＋”在当前选中目录下插入编辑行，提交调用 createDir", async () => {
    useListView.setState({ dirFilter: "a" });
    const { container, getByLabelText } = render(<DirTree nodes={nodes} total={3} />);
    fireEvent.click(getByLabelText(t("tree.newDir")));
    expect(useDirEdit.getState().edit).toEqual({ kind: "new", parent: "a" });
    const rows = [...container.querySelectorAll(".dir-item, .dir-edit")];
    const i = rows.findIndex((r) => r.classList.contains("dir-edit"));
    expect(rows[i - 1].getAttribute("title")).toBe("a");
    const input = container.querySelector(".dir-edit input") as HTMLInputElement;
    expect(input.value).toBe(t("dir.new.default"));
    await act(async () => { fireEvent.keyDown(input, { key: "Enter" }); });
    expect(createDir).toHaveBeenCalledWith("a", t("dir.new.default"));
    expect(useDirEdit.getState().edit).toBeNull();
  });

  it("新建带 then 时走 transferTo newChild", async () => {
    const then = { copy: true, ids: [1 as never], names: new Map() };
    useDirEdit.setState({ edit: { kind: "new", parent: "", then } });
    const { container } = render(<DirTree nodes={nodes} total={3} />);
    const input = container.querySelector(".dir-edit input") as HTMLInputElement;
    await act(async () => { fireEvent.keyDown(input, { key: "Enter" }); });
    expect(transferTo).toHaveBeenCalledWith("copy", { kind: "newChild", parent: "", name: t("dir.new.default") }, { ids: then.ids, names: then.names });
    expect(createDir).not.toHaveBeenCalled();
  });

  it("双击目录名进入改名，提交调用 renameDir", async () => {
    const { container } = render(<DirTree nodes={nodes} total={3} />);
    fireEvent.doubleClick(container.querySelector(".dir-item[title='a/b']")!);
    expect(useDirEdit.getState().edit).toEqual({ kind: "rename", dir: "a/b" });
    const input = container.querySelector(".dir-edit input") as HTMLInputElement;
    expect(input.value).toBe("b");
    fireEvent.change(input, { target: { value: "bb" } });
    await act(async () => { fireEvent.keyDown(input, { key: "Enter" }); });
    expect(renameDir).toHaveBeenCalledWith("a/b", "bb");
  });

  it("双击受守卫的目录不进入改名", () => {
    useLibrary.setState({ rootLibs: [{ id: 1, rel: "a" }] });
    const { container } = render(<DirTree nodes={nodes} total={3} />);
    fireEvent.doubleClick(container.querySelector(".dir-item[title='a']")!);
    expect(useDirEdit.getState().edit).toBeNull();
  });

  it("非递归会话点子目录调用 openSubdir，不设筛选", () => {
    setRoot(false);
    const { container } = render(<DirTree nodes={nodes} total={3} />);
    fireEvent.click(container.querySelector(".dir-item[title='a/b']")!);
    expect(openSubdir).toHaveBeenCalledWith("a/b");
    expect(useListView.getState().dirFilter).toBeNull();
  });

  it("非递归会话里子目录行不显示张数（只读了第一层，0 会被误读为空），“全部”照常显示", () => {
    setRoot(false);
    const { container } = render(<DirTree nodes={nodes} total={3} />);
    expect(container.querySelector(".dir-item[title='a'] .dir-count")).toBeNull();
    expect(container.querySelector(".dir-item[title='c'] .dir-count")).toBeNull();
    expect(container.querySelector(".dir-item:not([title]) .dir-count")?.textContent).toBe("3");
  });

  it("新建文件夹成功后把选中的新行滚到可见", async () => {
    const spy = vi.fn();
    const orig = HTMLElement.prototype.scrollIntoView;
    HTMLElement.prototype.scrollIntoView = spy;
    try {
      vi.mocked(createDir).mockImplementationOnce(async () => {
        useListView.setState({ dirFilter: `c/${t("dir.new.default")}` });
        return null;
      });
      useListView.setState({ dirFilter: "c" });
      const { container, getByLabelText, rerender } = render(<DirTree nodes={nodes} total={3} />);
      fireEvent.click(getByLabelText(t("tree.newDir")));
      const input = container.querySelector(".dir-edit input") as HTMLInputElement;
      await act(async () => { fireEvent.keyDown(input, { key: "Enter" }); });
      expect(spy).not.toHaveBeenCalled(); // 新行还没进树
      rerender(<DirTree nodes={[...nodes, { dir: `c/${t("dir.new.default")}`, name: t("dir.new.default"), depth: 1, count: 0, total: 0 }]} total={3} />);
      expect(spy).toHaveBeenCalledTimes(1);
      expect(spy.mock.contexts[0]).toBe(container.querySelector(`.dir-item[title='c/${t("dir.new.default")}']`));
      rerender(<DirTree nodes={[...nodes, { dir: `c/${t("dir.new.default")}`, name: t("dir.new.default"), depth: 1, count: 0, total: 0 }]} total={4} />);
      expect(spy).toHaveBeenCalledTimes(1); // 只滚一次
    } finally {
      HTMLElement.prototype.scrollIntoView = orig;
    }
  });

  it("编辑中换根（generation 变）收起编辑行", () => {
    useDirEdit.setState({ edit: { kind: "new", parent: "" } });
    const { container } = render(<DirTree nodes={nodes} total={3} />);
    expect(container.querySelector(".dir-edit")).not.toBeNull();
    act(() => useCatalog.setState({ root: { generation: 2, kind: "folder", path: "/r2", name: "r2", recursive: true, focus: null } }));
    expect(useDirEdit.getState().edit).toBeNull();
    expect(container.querySelector(".dir-edit")).toBeNull();
  });

  it("编辑中进搜索会话收起编辑行，不会对虚拟根建目录", () => {
    useDirEdit.setState({ edit: { kind: "new", parent: "" } });
    const { container } = render(<DirTree nodes={nodes} total={3} />);
    act(() => useCatalog.setState({ root: { generation: 1, kind: "search", path: "", name: "s", recursive: true, focus: null } }));
    expect(container.querySelector(".dir-edit")).toBeNull();
    expect(useDirEdit.getState().edit).toBeNull();
    expect(createDir).not.toHaveBeenCalled();
  });

  it("编辑的目标目录从树里消失时收起（new 的父目录、rename 的目录）", () => {
    useDirEdit.setState({ edit: { kind: "new", parent: "a" } });
    const { rerender } = render(<DirTree nodes={nodes} total={3} />);
    expect(useDirEdit.getState().edit).not.toBeNull();
    rerender(<DirTree nodes={nodes.filter((n) => n.dir !== "a")} total={3} />);
    expect(useDirEdit.getState().edit).toBeNull();
    useDirEdit.setState({ edit: { kind: "rename", dir: "c" } });
    rerender(<DirTree nodes={nodes.filter((n) => n.dir !== "c")} total={3} />);
    expect(useDirEdit.getState().edit).toBeNull();
  });

  it("Mod+Shift+N 有选中图时也只新建空文件夹", () => {
    const off = registerCommands(fileCommands(false));
    try {
      useSelection.setState({ ids: new Set([1, 2] as never[]), focus: 1 as never, anchor: 1 as never });
      const c = findCommand({ key: "N", ctrlKey: true, metaKey: false, altKey: false, shiftKey: true } as KeyboardEvent, "grid", false, false);
      expect(c?.id).toBe("dir.new");
      c!.run({ shift: true, repeat: false });
      const e = useDirEdit.getState().edit;
      expect(e).toEqual({ kind: "new", parent: "" });
    } finally {
      off();
    }
  });
});
