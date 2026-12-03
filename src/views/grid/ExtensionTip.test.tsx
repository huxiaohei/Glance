// @vitest-environment jsdom
import { act, fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { t } from "../../i18n";
import { collectorOpenStore } from "../../ipc/api";
import { useCollector } from "../../stores/collector";
import { useLibrary } from "../../stores/library";
import { DEFAULT_SETTINGS, useSettings } from "../../stores/settings";
import ExtensionTip from "./ExtensionTip";

vi.mock("../../ipc/api");

const refresh = vi.fn(async () => {});

function setup(over: { chrome?: boolean; edge?: boolean; inbox?: boolean; installed?: boolean } = {}) {
  useLibrary.setState({ rootIsInbox: over.inbox ?? true });
  useCollector.setState({
    status: { state: over.installed ? "outdated" : "notInstalled" } as never,
    storeReady: { chrome: over.chrome ?? true, edge: over.edge ?? false },
    refresh,
  });
}

beforeEach(() => {
  vi.clearAllMocks();
  useSettings.setState({ settings: { ...DEFAULT_SETTINGS, extensionTip: true } });
  useLibrary.setState(useLibrary.getInitialState());
});

describe("ExtensionTip", () => {
  it("renders a note with text and only the ready store button", () => {
    setup();
    render(<ExtensionTip />);
    expect(screen.getByRole("note")).toBeTruthy();
    expect(screen.getByText(t("extTip.text"))).toBeTruthy();
    expect(screen.getByRole("button", { name: t("extTip.chrome") })).toBeTruthy();
    expect(screen.queryByRole("button", { name: t("extTip.edge") })).toBeNull();
  });

  it("shows both buttons when both stores are ready", () => {
    setup({ edge: true });
    render(<ExtensionTip />);
    expect(screen.getByRole("button", { name: t("extTip.edge") })).toBeTruthy();
  });

  it("opens the store", () => {
    setup();
    render(<ExtensionTip />);
    fireEvent.click(screen.getByRole("button", { name: t("extTip.chrome") }));
    expect(collectorOpenStore).toHaveBeenCalledWith("chrome");
  });

  it("dismiss turns the setting off and hides the banner", () => {
    setup();
    render(<ExtensionTip />);
    fireEvent.click(screen.getByRole("button", { name: t("extTip.dismiss") }));
    expect(useSettings.getState().settings.extensionTip).toBe(false);
    expect(screen.queryByRole("note")).toBeNull();
  });

  it("refreshes status on window focus", () => {
    setup();
    const { unmount } = render(<ExtensionTip />);
    expect(refresh).toHaveBeenCalledTimes(1);
    act(() => {
      window.dispatchEvent(new Event("focus"));
    });
    expect(refresh).toHaveBeenCalledTimes(2);
    unmount();
    window.dispatchEvent(new Event("focus"));
    expect(refresh).toHaveBeenCalledTimes(2);
  });

  it("does not refresh on mount or focus outside the inbox", () => {
    setup({ inbox: false });
    render(<ExtensionTip />);
    act(() => {
      window.dispatchEvent(new Event("focus"));
    });
    expect(refresh).not.toHaveBeenCalled();
  });

  it("renders nothing when the condition fails", () => {
    setup({ inbox: false });
    render(<ExtensionTip />);
    expect(screen.queryByRole("note")).toBeNull();
  });
});
