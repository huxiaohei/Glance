// @vitest-environment jsdom
import { act, fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../../ipc/api");
const mac = vi.hoisted(() => ({ on: false }));
vi.mock("../../app/keys", () => ({
  get IS_MAC() {
    return mac.on;
  },
}));

import { setLanguage, t } from "../../i18n";
import { collectorRepair, collectorStatus } from "../../ipc/api";
import type { CollectorInfo, CollectorStatus } from "../../ipc/types";
import { useCollector } from "../../stores/collector";
import * as settingsStore from "../../stores/settings";
import CollectorSettings from "./CollectorSettings";

const info = (status: CollectorStatus, chrome = true, edge = true): CollectorInfo => ({ status, storeReady: { chrome, edge } });
const show = async (i: CollectorInfo) => {
  vi.mocked(collectorStatus).mockResolvedValue(i);
  const r = render(<CollectorSettings />);
  await act(async () => {});
  return r;
};

beforeEach(() => {
  setLanguage("zh-CN");
  vi.clearAllMocks();
  useCollector.setState({ status: null, storeReady: { chrome: false, edge: false } });
});

describe("CollectorSettings", () => {
  it("各状态显示对应文案", async () => {
    const cases: [CollectorStatus, string][] = [
      [{ state: "notInstalled" }, t("settings.collector.notInstalled")],
      [{ state: "needsRepair", reason: "missing" }, t("settings.collector.needsRepair")],
      [{ state: "outdated" }, t("settings.collector.outdated")],
      [{ state: "noBrowser" }, t("settings.collector.noBrowser")],
    ];
    for (const [s, text] of cases) {
      const { unmount } = await show(info(s));
      expect(screen.getByRole("status").textContent).toBe(text);
      unmount();
    }
    await show(info({ state: "connected", lastSeenMs: 1_700_000_000_000, ext: "1.0.0" }));
    const txt = screen.getByRole("status").textContent!;
    expect(txt).toContain("已连接");
    expect(txt).toContain("1.0.0");
  });

  it("needsRepair 时“修复连接”可点并调用 collectorRepair；其他状态置灰", async () => {
    vi.mocked(collectorRepair).mockResolvedValue(info({ state: "notInstalled" }));
    const { container, unmount } = await show(info({ state: "needsRepair", reason: "wrongPath" }));
    const btn = container.querySelector<HTMLButtonElement>("button[data-act=repair]")!;
    expect(btn.disabled).toBe(false);
    await act(async () => void fireEvent.click(btn));
    expect(collectorRepair).toHaveBeenCalled();
    expect(screen.getByRole("status").textContent).toBe(t("settings.collector.notInstalled"));
    unmount();
    const r = await show(info({ state: "outdated" }));
    expect(r.container.querySelector<HTMLButtonElement>("button[data-act=repair]")!.disabled).toBe(true);
  });

  it("transient 时说明先把 Glance 拖进应用程序", async () => {
    await show(info({ state: "needsRepair", reason: "transient" }));
    expect(screen.getByText(t("settings.collector.transient"))).toBeTruthy();
  });

  it("storeReady 为假的商店按钮 disabled 并旁注“即将上架”", async () => {
    const { container } = await show(info({ state: "notInstalled" }, false, true));
    expect(container.querySelector<HTMLButtonElement>("button[data-act=chrome]")!.disabled).toBe(true);
    expect(container.querySelector<HTMLButtonElement>("button[data-act=edge]")!.disabled).toBe(false);
    expect(screen.getAllByText(t("settings.collector.soon")).length).toBe(1);
  });

  it("“macOS 上要先打开一次”只在 macOS 显示", async () => {
    mac.on = false;
    const r = await show(info({ state: "notInstalled" }));
    expect(screen.queryByText(t("settings.collector.macHint"))).toBeNull();
    r.unmount();
    mac.on = true;
    await show(info({ state: "notInstalled" }));
    expect(screen.getByText(t("settings.collector.macHint"))).toBeTruthy();
    mac.on = false;
  });

  it("有“没装扩展时在收集箱里提示”勾选框，取消勾选保存 extensionTip: false", async () => {
    const spy = vi.spyOn(settingsStore, "updateSettings").mockImplementation(() => {});
    await show(info({ state: "notInstalled" }));
    const box = screen.getByLabelText(t("settings.extensionTip")) as HTMLInputElement;
    expect(box.checked).toBe(true);
    fireEvent.click(box);
    expect(spy).toHaveBeenCalledWith({ extensionTip: false });
    spy.mockRestore();
  });
});
