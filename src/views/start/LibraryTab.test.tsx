// @vitest-environment jsdom
import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { t } from "../../i18n";
import type { LibraryInfo } from "../../ipc/types";
import { thumbKeyUrl } from "../../lib/glanceUrl";
import { useCollector } from "../../stores/collector";
import { useLibrary } from "../../stores/library";

vi.mock("../../ipc/api", () => ({}));
vi.mock("../../app/libraryActions", () => ({ openLibrary: vi.fn(), pickAndAddLibrary: vi.fn() }));
vi.mock("../../app/createLibrary", () => ({ createLibrary: vi.fn() }));
vi.mock("../../app/contextMenu", () => ({ showStartLibraryMenu: vi.fn() }));

import { createLibrary } from "../../app/createLibrary";
import { showStartLibraryMenu } from "../../app/contextMenu";
import { openLibrary, pickAndAddLibrary } from "../../app/libraryActions";
import LibraryTab from "./LibraryTab";

const lib = (o: Partial<LibraryInfo>): LibraryInfo => ({
  id: 1, name: "参考", path: "/r/参考", count: 3, state: "ready", isDefault: false, thumbs: [], ...o,
});
const openInbox = vi.fn(async () => true);

beforeEach(() => {
  vi.clearAllMocks();
  useCollector.setState({ inbox: 0, openInbox } as never);
  useLibrary.setState({ libraries: [] });
});

describe("LibraryTab", () => {
  it("lists_libraries_with_thumbs_and_default_mark", () => {
    useLibrary.setState({
      libraries: [lib({ isDefault: true, thumbs: ["k1"] }), lib({ id: 2, name: "旧盘", path: "/v/旧盘" })],
    });
    const { container } = render(<LibraryTab />);
    const rows = container.querySelectorAll(".start-lib-row:not(.start-lib-inbox)");
    expect(rows.length).toBe(2);
    expect(rows[0].textContent).toContain(t("start.defaultLib"));
    expect(rows[1].textContent).not.toContain(t("start.defaultLib"));
    expect(rows[0].querySelector("img")!.getAttribute("src")).toBe(thumbKeyUrl("k1"));
  });

  it("offline_row_is_disabled", () => {
    useLibrary.setState({ libraries: [lib({ state: "offline" })] });
    render(<LibraryTab />);
    const main = screen.getByTitle("/r/参考");
    expect(main.getAttribute("aria-disabled")).toBe("true");
    fireEvent.click(main);
    expect(openLibrary).not.toHaveBeenCalled();
  });

  it("click_row_opens_library", () => {
    useLibrary.setState({ libraries: [lib({ id: 5 })] });
    render(<LibraryTab />);
    fireEvent.click(screen.getByTitle("/r/参考"));
    expect(openLibrary).toHaveBeenCalledWith(5);
  });

  it("right_click_shows_menu", () => {
    const l = lib({});
    useLibrary.setState({ libraries: [l] });
    render(<LibraryTab />);
    fireEvent.contextMenu(screen.getByTitle("/r/参考"));
    expect(showStartLibraryMenu).toHaveBeenCalledWith(l);
  });

  it("inbox_row_under_default_library", () => {
    useLibrary.setState({ libraries: [lib({ isDefault: true })] });
    useCollector.setState({ inbox: 2 } as never);
    render(<LibraryTab />);
    const row = screen.getByText(t("sidebar.inbox")).closest("button")!;
    expect(row.textContent).toContain("2");
    fireEvent.click(row);
    expect(openInbox).toHaveBeenCalled();
  });

  it("inbox_row_shows_thumbs_path_and_count_like_library_rows", () => {
    useLibrary.setState({
      libraries: [lib({ isDefault: true, inbox: { path: "/r/参考/收集箱", count: 12, thumbs: ["i1", "i2"] } })],
    });
    render(<LibraryTab />);
    const row = screen.getByTitle("/r/参考/收集箱");
    expect(row.textContent).toContain(t("sidebar.inbox"));
    expect(row.querySelector(".recent-path")!.textContent).toBe("/r/参考/收集箱");
    expect(row.querySelector(".recent-count")!.textContent).toBe(t("start.count", { n: 12 }));
    expect(row.querySelectorAll(".recent-thumb").length).toBe(4);
    expect([...row.querySelectorAll("img")].map((i) => i.getAttribute("src"))).toEqual([thumbKeyUrl("i1"), thumbKeyUrl("i2")]);
  });

  it("inbox_row_without_count_when_never_opened", () => {
    useLibrary.setState({ libraries: [lib({ isDefault: true, inbox: { path: "/r/参考/收集箱", count: null, thumbs: [] } })] });
    render(<LibraryTab />);
    expect(screen.getByTitle("/r/参考/收集箱").querySelector(".recent-count")).toBeNull();
  });

  it("inbox_row_disabled_when_default_library_offline", () => {
    useLibrary.setState({ libraries: [lib({ isDefault: true, state: "offline" })] });
    render(<LibraryTab />);
    const row = screen.getByText(t("sidebar.inbox")).closest("button")!;
    expect(row.getAttribute("aria-disabled")).toBe("true");
    fireEvent.click(row);
    expect(openInbox).not.toHaveBeenCalled();
  });

  it("no_inbox_row_without_default", () => {
    useLibrary.setState({ libraries: [lib({})] });
    render(<LibraryTab />);
    expect(screen.queryByText(t("sidebar.inbox"))).toBeNull();
  });

  it("empty_shows_guide", () => {
    const { container } = render(<LibraryTab />);
    expect(container.querySelector(".start-lib-empty")).not.toBeNull();
    fireEvent.click(screen.getByText(t("start.newLibrary")));
    expect(createLibrary).toHaveBeenCalled();
    fireEvent.click(screen.getByText(t("start.useFolderAsLibrary")));
    expect(pickAndAddLibrary).toHaveBeenCalled();
  });

  it("list_has_new_and_use_folder_buttons", () => {
    useLibrary.setState({ libraries: [lib({})] });
    render(<LibraryTab />);
    fireEvent.click(screen.getByText(t("start.newLibrary")));
    expect(createLibrary).toHaveBeenCalled();
    fireEvent.click(screen.getByText(t("start.useFolderAsLibrary")));
    expect(pickAndAddLibrary).toHaveBeenCalled();
  });
});
