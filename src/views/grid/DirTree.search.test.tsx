// @vitest-environment jsdom
import { fireEvent, render } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../../ipc/api");
vi.mock("../../app/nativeMenu", () => ({ popup: vi.fn(async () => {}) }));

import { popup } from "../../app/nativeMenu";
import { useCatalog } from "../../stores/catalog";
import { useListView } from "../../stores/listView";
import DirTree from "./DirTree";

const nodes = [{ dir: "库/a", name: "a", depth: 0, count: 1, total: 1 }];
const setRoot = (kind: "folder" | "search") =>
  useCatalog.setState({ root: { generation: 1, kind, path: kind === "search" ? "" : "/r", name: "r", recursive: true, focus: null } });

beforeEach(() => {
  vi.mocked(popup).mockClear();
  useListView.setState({ dirFilter: null, sidebarCollapsed: { libraries: false, smart: false, tags: false, tree: false } });
});

describe("DirTree 在搜索会话里", () => {
  it("文件夹里每行带 data-drop-dir", () => {
    setRoot("folder");
    const { container } = render(<DirTree nodes={nodes} total={1} />);
    expect(container.querySelectorAll("[data-drop-dir]")).toHaveLength(2);
  });

  it("搜索会话里没有任何 data-drop-dir，但仍可点选筛选", () => {
    setRoot("search");
    const { container } = render(<DirTree nodes={nodes} total={1} />);
    expect(container.querySelector("[data-drop-dir]")).toBeNull();
    fireEvent.click(container.querySelector(".dir-item[title='库/a']")!);
    expect(useListView.getState().dirFilter).toBe("库/a");
  });

  it("搜索会话里右键不弹菜单", () => {
    setRoot("search");
    const { container } = render(<DirTree nodes={nodes} total={1} />);
    fireEvent.contextMenu(container.querySelector(".dir-item[title='库/a']")!);
    expect(popup).not.toHaveBeenCalled();
  });
});
