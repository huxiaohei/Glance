// @vitest-environment jsdom
import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { t } from "../../i18n";
import { editClose, editOpen, editParamsGet, editPreview } from "../../ipc/api";
import type { EditOpened } from "../../ipc/types";
import { useEditUi } from "../../stores/editUi";
import { DEFAULT_SETTINGS, useSettings } from "../../stores/settings";
import SaveBar from "./SaveBar";

vi.mock("../../ipc/api");
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));

const opened = (o: Partial<EditOpened> = {}): EditOpened => ({
  session: 1, width: 100, height: 50, proxyW: 100, proxyH: 50, srcFormat: "jpeg", hasAlpha: false, fileSize: 1000, overwriteAllowed: true, ...o,
});

async function mount(o: Partial<EditOpened>) {
  vi.mocked(editOpen).mockResolvedValue(opened(o));
  await act(() => useEditUi.getState().open(2));
  render(<SaveBar />);
  fireEvent.click(screen.getByRole("button", { name: t("edit.save.more") }));
}

beforeEach(() => {
  vi.mocked(editParamsGet).mockRejectedValue("none");
  vi.mocked(editClose).mockResolvedValue();
  vi.mocked(editPreview).mockImplementation(async (_s, rev) => ({ rev, bytes: 10, approx: false, format: "jpeg", width: 100, height: 50 }));
  useSettings.setState({ settings: DEFAULT_SETTINGS });
});
afterEach(() => {
  act(() => useEditUi.getState().close());
  vi.clearAllMocks();
});

describe("SaveBar", () => {
  it("no_overwrite_item_when_not_allowed", async () => {
    await mount({ srcFormat: "svg", overwriteAllowed: false });
    expect(screen.queryByRole("menuitem", { name: t("edit.save.overwrite") })).toBeNull();
    expect(screen.getByRole("menuitem", { name: t("edit.save.as") })).toBeTruthy();
  });

  it("main_button_is_copy_even_if_setting_is_overwrite", async () => {
    useSettings.setState({ settings: { ...DEFAULT_SETTINGS, editSaveMode: "overwrite" } });
    await mount({ srcFormat: "psd", overwriteAllowed: false });
    expect(screen.getByRole("button", { name: t("edit.save.copy") })).toBeTruthy();
    expect(screen.queryByRole("menuitem", { name: t("edit.save.overwrite") })).toBeNull();
    expect(screen.queryByRole("menuitem", { name: t("edit.save.copy") })).toBeNull();
  });

  it("overwrite_item_present_when_allowed", async () => {
    await mount({});
    expect(screen.getByRole("menuitem", { name: t("edit.save.overwrite") })).toBeTruthy();
  });
});
