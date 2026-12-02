// @vitest-environment jsdom
import { act, fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../../ipc/api");

import { setLanguage, t } from "../../i18n";
import { indexRebuild, indexStatus, onSearchEvent } from "../../ipc/api";
import type { IndexStatus, SearchEvent } from "../../ipc/types";
import ConfirmPrompt from "../common/ConfirmPrompt";
import IndexSettings from "./IndexSettings";

let handler: (e: SearchEvent) => void = () => {};
const st = (o: Partial<IndexStatus> = {}): IndexStatus => ({ indexed: 120, total: 150, bytes: 2048, unwatched: 0, ...o });
const show = async (s: IndexStatus) => {
  vi.mocked(indexStatus).mockResolvedValue(s);
  const r = render(
    <>
      <IndexSettings />
      <ConfirmPrompt />
    </>,
  );
  await act(async () => {});
  return r;
};

beforeEach(() => {
  setLanguage("zh-CN");
  vi.clearAllMocks();
  vi.mocked(onSearchEvent).mockImplementation(async (h) => {
    handler = h;
    return () => {};
  });
  vi.mocked(indexRebuild).mockResolvedValue(undefined);
});

describe("IndexSettings", () => {
  it("显示已索引数与占用空间", async () => {
    await show(st());
    const txt = screen.getByRole("status").textContent!;
    expect(txt).toContain("120");
    expect(txt).toContain("150");
    expect(txt).toContain("2.0 KB");
  });

  it("unwatched 为 0 不显示提示，大于 0 显示", async () => {
    const { unmount } = await show(st());
    expect(screen.queryByText(t("settings.index.unwatched"))).toBeNull();
    unmount();
    await show(st({ unwatched: 2 }));
    expect(screen.getByText(t("settings.index.unwatched"))).toBeTruthy();
  });

  it("收到 indexState 事件后刷新数字", async () => {
    await show(st());
    await act(async () => handler({ type: "indexState", ...st({ indexed: 149 }) }));
    expect(screen.getByRole("status").textContent).toContain("149");
  });

  it("确认后才调用 indexRebuild，取消不调用", async () => {
    await show(st());
    fireEvent.click(screen.getByRole("button", { name: t("settings.index.rebuild") }));
    await act(async () => {});
    expect(indexRebuild).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: t("prompt.cancel") }));
    await act(async () => {});
    expect(indexRebuild).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: t("settings.index.rebuild") }));
    await act(async () => {});
    fireEvent.click(screen.getByRole("button", { name: t("settings.index.rebuildConfirm") }));
    await act(async () => {});
    expect(indexRebuild).toHaveBeenCalledTimes(1);
  });
});
