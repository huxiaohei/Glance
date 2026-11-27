// @vitest-environment jsdom
import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { t } from "../../i18n";
import { editClose, editOpen, editParamsGet, editPreview } from "../../ipc/api";
import type { EditOpened, PreviewResult } from "../../ipc/types";
import { useEditUi } from "../../stores/editUi";
import { DEFAULT_SETTINGS, useSettings } from "../../stores/settings";
import ConvertTab from "./ConvertTab";
import SaveBar from "./SaveBar";
import SizeFooter from "./SizeFooter";

vi.mock("../../ipc/api");
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));

const opened = (o: Partial<EditOpened> = {}): EditOpened => ({
  session: 1, width: 100, height: 50, proxyW: 100, proxyH: 50, srcFormat: "svg", hasAlpha: true, fileSize: 1000, overwriteAllowed: false, ...o,
});
const result = (o: Partial<PreviewResult> = {}): PreviewResult => ({ rev: 1, bytes: 500, approx: false, format: "png", width: 200, height: 100, ...o });

const settle = () => act(async () => {
  for (let i = 0; i < 10; i++) await Promise.resolve();
});

async function mount(o: Partial<EditOpened> = {}, r: Partial<PreviewResult> = {}) {
  vi.mocked(editOpen).mockResolvedValue(opened(o));
  vi.mocked(editPreview).mockImplementation(async (_s, rev) => result({ rev, ...r }));
  await act(() => useEditUi.getState().open(2, { tab: "convert" }));
  render(<><ConvertTab /><SizeFooter /><SaveBar /></>);
  await settle();
}

beforeEach(() => {
  vi.mocked(editParamsGet).mockRejectedValue("none");
  vi.mocked(editClose).mockResolvedValue();
  useSettings.setState({ settings: DEFAULT_SETTINGS });
});
afterEach(() => {
  act(() => useEditUi.getState().close());
  vi.clearAllMocks();
});

const lastParams = () => vi.mocked(editPreview).mock.calls[vi.mocked(editPreview).mock.calls.length - 1][2];

describe("ConvertTab 的 SVG 输出尺寸", () => {
  it("svg_size_row_only_for_svg", async () => {
    await mount({ srcFormat: "svg" });
    expect(screen.getByText(t("edit.convert.svgSize"))).toBeTruthy();
    act(() => useEditUi.getState().close());
    document.body.innerHTML = "";
    await mount({ srcFormat: "png" });
    expect(screen.queryByText(t("edit.convert.svgSize"))).toBeNull();
  });

  it("scale_buttons_set_params", async () => {
    await mount();
    await act(async () => { fireEvent.click(screen.getByRole("radio", { name: "3×" })); });
    expect(useEditUi.getState().convert.svgSize).toEqual({ kind: "scale", scale: 3 });
  });

  it("custom_long_edge_clamped", async () => {
    await mount();
    await act(async () => { fireEvent.click(screen.getByRole("radio", { name: t("edit.convert.custom") })); });
    const input = screen.getByRole("spinbutton", { name: t("edit.convert.svgSize") });
    await act(async () => { fireEvent.change(input, { target: { value: "20000" } }); });
    expect(useEditUi.getState().convert.svgSize).toEqual({ kind: "longEdge", px: 16384 });
    expect((input as HTMLInputElement).value).toBe("16384");
    expect(lastParams()).toMatchObject({ svgSize: { kind: "longEdge", px: 16384 } });
  });

  it("footer_shows_output_pixels_for_svg", async () => {
    await mount({}, { width: 4000, height: 3000 });
    expect(screen.getByText(/4000×3000/)).toBeTruthy();
  });

  it("too_large_blocks_save", async () => {
    await mount({}, { width: 16000, height: 8000 });
    expect(screen.getByText(t("edit.convert.tooLarge"))).toBeTruthy();
    expect((screen.getByRole("button", { name: t("edit.save.copy") }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("not_too_large_at_limit", async () => {
    await mount({}, { width: 10000, height: 10000 });
    expect(screen.queryByText(t("edit.convert.tooLarge"))).toBeNull();
    expect((screen.getByRole("button", { name: t("edit.save.copy") }) as HTMLButtonElement).disabled).toBe(false);
  });
});
