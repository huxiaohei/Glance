import { beforeEach, describe, expect, it, vi } from "vitest";
import { clipboardCopyCoords, openInMaps } from "../ipc/api";
import { setLanguage } from "../i18n";
import { useToast } from "../stores/toast";
import { copyCoords, showInMaps } from "./gpsActions";

vi.mock("../ipc/api");
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn() }));

beforeEach(() => {
  setLanguage("zh-CN");
  useToast.setState({ current: null });
  vi.mocked(clipboardCopyCoords).mockReset();
  vi.mocked(openInMaps).mockReset();
});

describe("gpsActions", () => {
  it("复制成功提示已复制坐标", async () => {
    vi.mocked(clipboardCopyCoords).mockResolvedValue();
    await copyCoords(7);
    expect(clipboardCopyCoords).toHaveBeenCalledWith(7);
    expect(useToast.getState().current?.text).toBe("已复制坐标");
  });
  it("复制失败显示错误原因", async () => {
    vi.mocked(clipboardCopyCoords).mockRejectedValue("notFound");
    await copyCoords(7);
    expect(useToast.getState().current?.text).not.toBe("已复制坐标");
    expect(useToast.getState().current?.text).toBeTruthy();
  });
  it("在地图中打开失败提示操作失败", async () => {
    vi.mocked(openInMaps).mockRejectedValue("boom");
    await showInMaps(3);
    expect(openInMaps).toHaveBeenCalledWith(3);
    expect(useToast.getState().current?.text).toBe("操作失败");
  });
  it("在地图中打开成功不出提示", async () => {
    vi.mocked(openInMaps).mockResolvedValue();
    await showInMaps(3);
    expect(useToast.getState().current).toBeNull();
  });
});
