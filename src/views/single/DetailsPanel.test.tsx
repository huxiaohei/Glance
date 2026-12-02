// @vitest-environment jsdom
import { act, fireEvent, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import css from "./single.css?raw";
import App from "../../App";
import { appVersion, basketRestore, clipboardCopyCoords, imageDetails, searchFeatures, onOpenRequest, libraryList, libraryPoke, onLibraryEvent, takeOpenRequest, thumbsSubscribe, thumbsWant, updateCheck } from "../../ipc/api";
import type { ImageDetails } from "../../ipc/types";
import { setLanguage, t } from "../../i18n";
import { useCatalog } from "../../stores/catalog";
import { useListView } from "../../stores/listView";
import { useNav } from "../../stores/nav";
import { useSelection } from "../../stores/selection";
import { useSingleUi } from "../../stores/singleUi";
import { useThumbs } from "../../stores/thumbs";
import { useToast } from "../../stores/toast";

const mac = vi.hoisted(() => ({ on: true }));
vi.mock("../../app/keys", async (orig) => ({
  ...(await orig<typeof import("../../app/keys")>()),
  get IS_MAC() {
    return mac.on;
  },
}));
vi.mock("../../ipc/api");
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({ onDragDropEvent: () => Promise.resolve(() => {}) }),
}));

let restore: (() => void)[] = [];
beforeEach(() => {
  // 详情请求去抖 120 ms：用假定时器推进
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  vi.mocked(thumbsSubscribe).mockResolvedValue();
  vi.mocked(takeOpenRequest).mockResolvedValue(null);
  vi.mocked(basketRestore).mockResolvedValue([]);
  vi.mocked(updateCheck).mockResolvedValue(null);
  vi.mocked(appVersion).mockResolvedValue("0.1.0");
  vi.mocked(onOpenRequest).mockResolvedValue(() => {});
  vi.mocked(libraryList).mockResolvedValue([]);
  vi.mocked(libraryPoke).mockResolvedValue();
  vi.mocked(onLibraryEvent).mockResolvedValue(() => {});
  vi.mocked(thumbsWant).mockResolvedValue([]);
  vi.mocked(imageDetails).mockReset();
  for (const prop of ["clientWidth", "clientHeight"] as const) {
    const desc = Object.getOwnPropertyDescriptor(Element.prototype, prop)!;
    Object.defineProperty(Element.prototype, prop, { configurable: true, get: () => 600 });
    restore.push(() => Object.defineProperty(Element.prototype, prop, desc));
  }
  const d = Object.getOwnPropertyDescriptor(HTMLImageElement.prototype, "decode");
  Object.defineProperty(HTMLImageElement.prototype, "decode", { configurable: true, value: () => Promise.resolve() });
  restore.push(() =>
    d ? Object.defineProperty(HTMLImageElement.prototype, "decode", d) : delete (HTMLImageElement.prototype as Partial<HTMLImageElement>).decode,
  );
  useCatalog.getState().reset();
  useNav.getState().reset();
  useThumbs.getState().reset();
  useSelection.getState().clear();
  useListView.setState({ collapsed: new Set(), dirFilter: null, includeSubdirs: true, sort: "name", cell: 160 });
  useSingleUi.setState({ infoOpen: false });
});
afterEach(() => {
  vi.useRealTimers();
  for (const r of restore.reverse()) r();
  restore = [];
});

const details = (over: Partial<ImageDetails> = {}): ImageDetails => ({
  path: "/p/a.png",
  mtimeMs: 1,
  color: "RGBA",
  bitDepth: 8,
  hasAlpha: true,
  dpi: [72, 72],
  animated: false,
  vector: false,
  multiPage: false,
  exif: [{ key: "make", value: "Canon" }],
  gps: null,
  ...over,
});

function setup() {
  const view = render(<App />);
  act(() => {
    useCatalog.getState().begin({ generation: 1, kind: "folder", path: "/p", name: "p", recursive: true, focus: null });
    useCatalog.getState().apply({
      type: "batch",
      generation: 1,
      entries: [1, 2].map((id) => ({ id, relPath: `${id}.png`, size: 2048, mtimeMs: 1 })),
    });
    useCatalog.getState().apply({ type: "dims", generation: 1, items: [{ id: 1, w: 40, h: 30 }, { id: 2, w: 50, h: 20 }] });
  });
  act(() => useNav.getState().openSingle(1));
  return view.container;
}
const panel = (c: HTMLElement) => c.querySelector(".details-panel");
const press = (key: string) => act(() => void fireEvent.keyDown(document.body, { key }));
/** 走过去抖时间，并让应答落地。 */
const flush = () => act(async () => void (await vi.advanceTimersByTimeAsync(120)));

describe("详细信息面板", () => {
  it("按 I 展开面板并请求详情；再按收起", async () => {
    vi.mocked(imageDetails).mockResolvedValue(details());
    const c = setup();
    expect(panel(c)).toBeNull();
    press("i");
    await flush();
    expect(panel(c)).not.toBeNull();
    expect(imageDetails).toHaveBeenCalledWith(1);
    expect(panel(c)!.textContent).toContain("/p/a.png");
    expect(panel(c)!.textContent).toContain("40 × 30");
    expect(panel(c)!.textContent).toContain("RGBA · 8 bit");
    expect(panel(c)!.textContent).toContain("Canon");
    press("i");
    expect(panel(c)).toBeNull();
  });

  it("vector_label_hides_depth_and_dpi", async () => {
    vi.mocked(imageDetails).mockResolvedValue(details({ vector: true, color: null, bitDepth: null, hasAlpha: null, dpi: null, exif: [] }));
    const c = setup();
    press("i");
    await flush();
    const text = panel(c)!.textContent!;
    expect(text).toContain(`40 × 30 · ${t("details.vector")}`);
    expect(text).not.toContain(t("details.dpi"));
    expect(text).not.toContain("bit");
  });

  it("顶栏按钮切换面板并显示激活态", async () => {
    vi.mocked(imageDetails).mockResolvedValue(details());
    const c = setup();
    const btn = () => c.querySelector<HTMLButtonElement>(".topbar-info")!;
    expect(btn().classList.contains("active")).toBe(false);
    act(() => void fireEvent.click(btn()));
    await flush();
    expect(btn().classList.contains("active")).toBe(true);
    expect(panel(c)).not.toBeNull();
  });

  it("面板关着时不请求详情", async () => {
    vi.mocked(imageDetails).mockResolvedValue(details());
    setup();
    act(() => useNav.getState().setCurrent(2));
    await flush();
    expect(imageDetails).not.toHaveBeenCalled();
  });

  it("切图后面板保持展开，内容换成新图的", async () => {
    vi.mocked(imageDetails).mockImplementation(async (id) => details({ path: `/p/${id}.png` }));
    const c = setup();
    press("i");
    await flush();
    expect(panel(c)!.textContent).toContain("/p/1.png");
    act(() => useNav.getState().setCurrent(2));
    await flush();
    expect(panel(c)).not.toBeNull();
    expect(panel(c)!.textContent).toContain("/p/2.png");
    expect(panel(c)!.textContent).toContain("50 × 20");
  });

  it("迟到的应答不覆盖当前图的内容", async () => {
    const pending = new Map<number, (d: ImageDetails) => void>();
    vi.mocked(imageDetails).mockImplementation((id) => new Promise((r) => pending.set(id, r)));
    const c = setup();
    press("i");
    await flush();
    act(() => useNav.getState().setCurrent(2));
    await flush();
    await act(async () => pending.get(2)!(details({ path: "/p/2.png" })));
    await act(async () => pending.get(1)!(details({ path: "/p/1.png" })));
    expect(panel(c)!.textContent).toContain("/p/2.png");
    expect(panel(c)!.textContent).not.toContain("/p/1.png");
  });

  it("快速连切时去抖：120 ms 内的多次换图只请求最后一张", async () => {
    vi.mocked(imageDetails).mockImplementation(async (id) => details({ path: `/p/${id}.png` }));
    const c = setup();
    press("i");
    act(() => void vi.advanceTimersByTime(60));
    act(() => useNav.getState().setCurrent(2));
    act(() => void vi.advanceTimersByTime(60));
    act(() => useNav.getState().setCurrent(1));
    act(() => void vi.advanceTimersByTime(60));
    act(() => useNav.getState().setCurrent(2));
    expect(imageDetails).not.toHaveBeenCalled();
    await flush();
    expect(imageDetails).toHaveBeenCalledTimes(1);
    expect(imageDetails).toHaveBeenCalledWith(2);
    expect(panel(c)!.textContent).toContain("/p/2.png");
  });

  it("位数与 DPI 的文字走界面文字表", async () => {
    vi.mocked(imageDetails).mockResolvedValue(details({ dpi: [300, 300] }));
    const lang = Object.getOwnPropertyDescriptor(Navigator.prototype, "language")!;
    Object.defineProperty(Navigator.prototype, "language", { configurable: true, get: () => "zh-CN" });
    restore.push(() => Object.defineProperty(Navigator.prototype, "language", lang));
    const c = setup();
    press("i");
    await flush();
    expect(panel(c)!.textContent).toContain("RGBA · 8 位");
    const labels = [...c.querySelectorAll(".details-label")].map((l) => l.textContent);
    expect(labels).toContain(t("details.dpi"));
  });

  it("宽或高为 0 时不显示尺寸行，也不漏出字面的 0", async () => {
    vi.mocked(imageDetails).mockResolvedValue(details());
    const c = setup();
    act(() => useCatalog.getState().apply({ type: "dims", generation: 1, items: [{ id: 1, w: 0, h: 30 }] }));
    press("i");
    await flush();
    // 第一组是标注（不在素材库时是说明与按钮），之后是文件、图像
    const image = c.querySelectorAll(".details-group")[2];
    expect([...image.childNodes].some((n) => n.nodeType === Node.TEXT_NODE && n.textContent === "0")).toBe(false);
    expect(panel(c)!.textContent).not.toContain("× 30");
  });

  it("没有 EXIF 时不显示拍摄信息一组；缺失的行不显示", async () => {
    vi.mocked(imageDetails).mockResolvedValue(
      details({ exif: [], color: null, bitDepth: null, hasAlpha: null, dpi: null }),
    );
    const c = setup();
    press("i");
    await flush();
    // 标注（不在素材库的说明）、文件、图像；没有来源时来源组不出现
    expect(c.querySelectorAll(".details-group").length).toBe(3);
    const rows = c.querySelectorAll(".details-row").length;
    expect(rows).toBe(5); // 文件名、路径、大小、修改时间、宽×高
  });

  it("组的顺序：标注在最上面，之后是文件；不在素材库时标注组是说明与“设为素材库”", async () => {
    vi.mocked(imageDetails).mockResolvedValue(details());
    const c = setup();
    press("i");
    await flush();
    const titles = [...c.querySelectorAll(".details-title")].map((h) => h.textContent);
    expect(titles.slice(0, 2)).toEqual([t("details.group.annot"), t("details.group.file")]);
    expect(panel(c)!.textContent).toContain(t("annot.makeLibrary"));
  });

  it("请求失败时显示“无法读取”，不抛错", async () => {
    vi.mocked(imageDetails).mockRejectedValue(new Error("boom"));
    const c = setup();
    press("i");
    await flush();
    expect(c.querySelector(".details-error")).not.toBeNull();
  });

  it("修改时间无效（NaN）时显示 — 而不是抛错", async () => {
    vi.mocked(imageDetails).mockResolvedValue(details({ mtimeMs: NaN }));
    const c = setup();
    press("i");
    await flush();
    expect(panel(c)!.textContent).toContain(`${t("details.modified")}—`);
  });

  it("连续渲染两次只创建一个日期格式化对象", async () => {
    // 换到本文件没用过的语言，保证缓存里一定没有它，与用例顺序无关
    setLanguage("zh-CN");
    vi.mocked(imageDetails).mockImplementation(async (id) => details({ path: `/p/${id}.png`, mtimeMs: 1000 + id }));
    const spy = vi.spyOn(Intl, "DateTimeFormat");
    const c = setup();
    press("i");
    await flush();
    act(() => useNav.getState().setCurrent(2));
    await flush();
    expect(panel(c)!.textContent).toContain("/p/2.png");
    expect(spy.mock.calls.length).toBe(1);
    spy.mockRestore();
    setLanguage("system");
  });

  describe("位置", () => {
    const gps = { coords: "31.23042° N, 121.47370° E", altitude: "12 m" };
    const open = async (over: Partial<ImageDetails>) => {
      vi.mocked(imageDetails).mockResolvedValue(details(over));
      const c = setup();
      press("i");
      await flush();
      return c;
    };
    const btn = (c: HTMLElement, name: string) =>
      [...c.querySelectorAll("button")].find((b) => b.textContent === name);
    beforeEach(() => {
      setLanguage("zh-CN");
      mac.on = true;
      useToast.setState({ current: null });
    });
    afterEach(() => setLanguage("system"));

    it("有位置与海拔：显示一组与复制按钮", async () => {
      const c = await open({ gps });
      const text = panel(c)!.textContent!;
      for (const s of ["位置", "坐标", "31.23042° N, 121.47370° E", "海拔", "12 m"]) expect(text).toContain(s);
      expect(btn(c, "复制坐标")).toBeTruthy();
    });

    it("没有海拔时没有“海拔”一行", async () => {
      const c = await open({ gps: { ...gps, altitude: null } });
      expect(panel(c)!.textContent).toContain("31.23042° N, 121.47370° E");
      expect(panel(c)!.textContent).not.toContain("海拔");
    });

    it("没有位置时没有这一组", async () => {
      const c = await open({ gps: null });
      expect(panel(c)!.textContent).not.toContain("位置");
      expect(btn(c, "复制坐标")).toBeUndefined();
    });

    it("“在地图中打开”只在 macOS 上有", async () => {
      expect(btn(await open({ gps }), "在地图中打开")).toBeTruthy();
    });
    it("非 macOS 没有“在地图中打开”", async () => {
      mac.on = false;
      const c = await open({ gps });
      expect(btn(c, "在地图中打开")).toBeUndefined();
      expect(btn(c, "复制坐标")).toBeTruthy();
    });

    it("点“复制坐标”按当前图复制并提示", async () => {
      vi.mocked(clipboardCopyCoords).mockResolvedValue();
      const c = await open({ gps });
      await act(async () => void fireEvent.click(btn(c, "复制坐标")!));
      expect(clipboardCopyCoords).toHaveBeenCalledTimes(1);
      expect(clipboardCopyCoords).toHaveBeenCalledWith(1);
      expect(useToast.getState().current?.text).toBe("已复制坐标");
    });

    it("英文界面", async () => {
      setLanguage("en");
      vi.mocked(clipboardCopyCoords).mockResolvedValue();
      const c = await open({ gps });
      const text = panel(c)!.textContent!;
      for (const s of ["Location", "Coordinates", "Altitude"]) expect(text).toContain(s);
      expect(btn(c, "Open in Maps")).toBeTruthy();
      await act(async () => void fireEvent.click(btn(c, "Copy Coordinates")!));
      expect(useToast.getState().current?.text).toBe("Coordinates copied");
    });
  });
});

describe("详细信息面板：主色与 AI 生图信息", () => {
  it("组顺序：主色、AI 生图信息在文件之前，位置最后", async () => {
    setLanguage("zh-CN");
    vi.mocked(searchFeatures).mockResolvedValue({ colors: [{ hex: "#CC3344", share: 0.6 }], alphaShare: 0 });
    vi.mocked(imageDetails).mockResolvedValue(
      details({
        ai: { tool: "webui", prompt: "a cat", negative: null },
        gps: { coords: "1° N, 2° E", altitude: null },
      }),
    );
    const c = setup();
    press("i");
    await flush();
    const titles = [...panel(c)!.querySelectorAll(".details-title")].map((h) => h.textContent!);
    const at = (name: string) => titles.findIndex((x) => x.includes(name));
    const order = ["主色", "AI 生图信息", "文件", "图像", "拍摄信息", "位置"].map(at);
    expect(order.every((i) => i >= 0)).toBe(true);
    expect([...order].sort((a, b) => a - b)).toEqual(order);
    setLanguage("system");
  });

  it("没有特征与 ai 时两组都不出现", async () => {
    setLanguage("zh-CN");
    vi.mocked(searchFeatures).mockResolvedValue(null);
    vi.mocked(imageDetails).mockResolvedValue(details());
    const c = setup();
    press("i");
    await flush();
    const text = panel(c)!.textContent!;
    expect(text).not.toContain("主色");
    expect(text).not.toContain("AI 生图信息");
    setLanguage("system");
  });

  it("面板宽 340 px，编辑与对比的 280 px 不动", () => {
    const rule = /\.details-panel\s*\{[^}]*\}/.exec(css)![0];
    expect(rule).toContain("width: 340px");
  });
});
