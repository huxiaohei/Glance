// @vitest-environment jsdom
import { act, fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { DEFAULT_SETTINGS, updateSettings, useSettings } from "../../stores/settings";
import { useCollector } from "../../stores/collector";
import { t } from "../../i18n";
import StartTabs from "./StartTabs";

vi.mock("./LibraryTab", () => ({ default: () => null }));
vi.mock("../../ipc/api", () => ({}));
vi.mock("../../app/openFolder", () => ({ openRecent: vi.fn() }));
vi.mock("../../stores/settings", async (orig) => ({
  ...(await orig<typeof import("../../stores/settings")>()),
  updateSettings: vi.fn(),
}));

const recentsTab = () => screen.getByRole("tab", { name: t("start.tabRecents") });
const libTab = () => screen.getByRole("tab", { name: new RegExp(t("start.tabLibraries", { n: 0 }).replace(/\d+$/, "")) });

beforeEach(() => {
  vi.mocked(updateSettings).mockClear();
  useSettings.setState({ settings: { ...DEFAULT_SETTINGS, startTab: "recents" } });
  useCollector.setState({ inbox: 0 });
});

describe("StartTabs", () => {
  it("opens_on_saved_tab", () => {
    useSettings.setState({ settings: { ...DEFAULT_SETTINGS, startTab: "libraries" } });
    render(<StartTabs />);
    expect(libTab().getAttribute("aria-selected")).toBe("true");
    expect(recentsTab().getAttribute("aria-selected")).toBe("false");
  });

  it("click_switches_and_saves", () => {
    useSettings.setState({ settings: { ...DEFAULT_SETTINGS, startTab: "libraries" } });
    render(<StartTabs />);
    fireEvent.click(recentsTab());
    expect(updateSettings).toHaveBeenCalledWith({ startTab: "recents" });
  });

  it("arrow_keys_move_between_tabs", () => {
    render(<StartTabs />);
    recentsTab().focus();
    fireEvent.keyDown(recentsTab(), { key: "ArrowRight" });
    expect(updateSettings).toHaveBeenCalledWith({ startTab: "libraries" });
    expect(document.activeElement).toBe(libTab());
  });

  it("inbox_dot_when_unread", () => {
    const { container } = render(<StartTabs />);
    expect(container.querySelector(".start-tab-dot")).toBeNull();
    act(() => useCollector.setState({ inbox: 3 }));
    expect(container.querySelector(".start-tab-dot")).not.toBeNull();
  });
});
