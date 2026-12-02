// @vitest-environment jsdom
import { act, fireEvent, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../../App";
import { t } from "../../i18n";
import { appVersion, basketRestore, basketCheck, imageStatus, onOpenRequest, libraryList, libraryPoke, onLibraryEvent, takeOpenRequest, thumbsSubscribe, thumbsWant, updateCheck } from "../../ipc/api";
import { switchStats } from "../../lib/perfMarks";
import { useBasket } from "../../stores/basket";
import { useCatalog } from "../../stores/catalog";
import { useCompareUi } from "../../stores/compareUi";
import { useListView } from "../../stores/listView";
import { topView, useNav } from "../../stores/nav";
import { useSelection } from "../../stores/selection";
import { DEFAULT_SETTINGS, useSettings } from "../../stores/settings";
import { useThumbs } from "../../stores/thumbs";

vi.mock("../../ipc/api");
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({ onDragDropEvent: () => Promise.resolve(() => {}) }),
}));
vi.mock("../../app/keys", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../app/keys")>()),
  IS_MAC: true,
}));

let restore: (() => void)[] = [];
const stubProp = (proto: object, prop: string, desc: PropertyDescriptor) => {
  const old = Object.getOwnPropertyDescriptor(proto, prop);
  Object.defineProperty(proto, prop, { configurable: true, ...desc });
  restore.push(() => (old ? Object.defineProperty(proto, prop, old) : delete (proto as Record<string, unknown>)[prop]));
};

// 每次 decode() 记下图片与当时的地址，由测试手动 resolve / reject
interface Decode { url: string; img: HTMLImageElement; resolve: () => void; reject: () => void }
let decodes: Decode[] = [];

beforeEach(() => {
  decodes = [];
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
  // 进入对比时的核对：这里不关心结果，挂起不返回（免得把篮里的图标成缺失）
  vi.mocked(basketCheck).mockReturnValue(new Promise(() => {}));
  stubProp(Element.prototype, "clientWidth", { get: () => 800 });
  stubProp(Element.prototype, "clientHeight", { get: () => 600 });
  stubProp(HTMLImageElement.prototype, "decode", {
    value(this: HTMLImageElement) {
      return new Promise<void>((resolve, reject) => {
        decodes.push({ url: this.src, img: this, resolve, reject: () => reject(new Error("decode failed")) });
      });
    },
  });
  useCatalog.getState().reset();
  useNav.getState().reset();
  useBasket.getState().clear();
  useThumbs.getState().reset();
  useSelection.getState().clear();
  useSettings.setState({ settings: DEFAULT_SETTINGS });
  useListView.setState({ collapsed: new Set(), dirFilter: null, includeSubdirs: true, sort: "name", cell: 160 });
});
afterEach(() => {
  vi.useRealTimers();
  for (const r of restore.reverse()) r();
  restore = [];
});

const url = (id: number) => `glance://localhost/image/${id}?v=1-1`;

/** 打开目录并加入条目；dirs 给出各 id 的所在目录（默认根目录），尺寸统一 2000×1000。 */
function setup(ids: number[], dirs: Record<number, string> = {}) {
  const view = render(<App />);
  act(() => {
    useCatalog.getState().begin({ generation: 1, kind: "folder", path: "/p", name: "p", recursive: true, focus: null });
    useCatalog.getState().apply({
      type: "batch",
      generation: 1,
      entries: ids.map((id) => ({
        id,
        relPath: dirs[id] ? `${dirs[id]}/${String(id).padStart(2, "0")}.jpg` : `${String(id).padStart(2, "0")}.jpg`,
        size: 1,
        mtimeMs: 1,
      })),
    });
    useCatalog.getState().apply({ type: "dims", generation: 1, items: ids.map((id) => ({ id, w: 2000, h: 1000 })) });
  });
  return view.container;
}
const openAt = (id: number) => act(() => useNav.getState().openSingle(id));
const key = (k: string, o: Partial<KeyboardEventInit> = {}) => {
  act(() => {
    fireEvent.keyDown(document.body, { key: k, ...o });
  });
};
// 按 id（原始版本 1-1）或完整地址找解码记录
const live = (k: number | string) => decodes.filter((d) => d.url === (typeof k === "number" ? url(k) : k));
async function decodeOk(...ids: (number | string)[]) {
  await act(async () => {
    for (const id of ids) for (const d of live(id)) d.resolve();
  });
}
async function decodeFail(id: number | string) {
  await act(async () => {
    for (const d of live(id)) d.reject();
  });
  // 加载也失败
  act(() => {
    for (const d of live(id)) fireEvent.error(d.img);
  });
}
/** 文件被改写：size 5、mtime 9（新地址 ?v=9-5），可选随后送达新尺寸。 */
function rewrite(id: number, dims?: { w: number; h: number }) {
  act(() => {
    useCatalog.getState().apply({ type: "batch", generation: 1, entries: [{ id, relPath: `${String(id).padStart(2, "0")}.jpg`, size: 5, mtimeMs: 9 }] });
    if (dims) useCatalog.getState().apply({ type: "dims", generation: 1, items: [{ id, ...dims }] });
  });
}
const url2 = (id: number) => `glance://localhost/image/${id}?v=9-5`;
const shown = (c: HTMLElement) => [...c.querySelectorAll(".stage img")].map((i) => i.getAttribute("src"));
const hint = (c: HTMLElement) => c.querySelector(".single-hint")?.textContent ?? null;
/** 等过 n 帧：切图耗时在新内容提交后的第二帧才记录。 */
async function nextFrames(n: number) {
  for (let i = 0; i < n; i++) await act(() => new Promise<void>((r) => requestAnimationFrame(() => r())));
}
const current = () => {
  const v = topView();
  return v.kind === "single" ? v.id : null;
};

describe("单张视图切图", () => {
  it("右键切到下一张；到最后一张再按显示“已是最后一张”且不循环", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const c = setup([1, 2, 3]);
    openAt(1);
    await decodeOk(1, 2, 3);
    expect(shown(c)).toEqual([url(1)]);

    key("ArrowLeft");
    expect(current()).toBe(1);
    expect(hint(c)).toBe(t("hint.first"));

    key("ArrowRight");
    expect(current()).toBe(2);
    // 已预解码：立即换上
    expect(shown(c)).toEqual([url(2)]);
    // 按住不放的自动重复同样切图
    key("ArrowRight", { repeat: true });
    expect(current()).toBe(3);
    expect(shown(c)).toEqual([url(3)]);

    key("ArrowRight");
    expect(current()).toBe(3);
    expect(hint(c)).toBe(t("hint.last"));
    // 1.5 秒后消失；连续触发时重新计时
    act(() => vi.advanceTimersByTime(1000));
    key("ArrowRight", { repeat: true });
    act(() => vi.advanceTimersByTime(1000));
    expect(hint(c)).toBe(t("hint.last"));
    act(() => vi.advanceTimersByTime(600));
    expect(hint(c)).toBeNull();
  });

  it("跨分组时提示新目录名", async () => {
    const c = setup([1, 2, 3, 4], { 2: "a", 3: "a", 4: "a/b" });
    openAt(1);
    key("ArrowRight");
    expect(current()).toBe(2);
    expect(hint(c)).toBe("a");
    key("ArrowRight");
    expect(current()).toBe(3);
    // 同组内不提示新的目录名（保留上一条直到消失）
    expect(hint(c)).toBe("a");
    key("ArrowRight");
    expect(hint(c)).toBe("a/b");
    key("Home");
    expect(current()).toBe(1);
    expect(hint(c)).toBe(t("grid.rootGroup"));
  });

  it("Home / End 跳到第一张和最后一张", async () => {
    const c = setup([1, 2, 3, 4, 5]);
    openAt(3);
    await decodeOk(3);
    const before = switchStats().count;
    key("End");
    expect(current()).toBe(5);
    key("End");
    expect(hint(c)).toBe(t("hint.last"));
    key("Home");
    expect(current()).toBe(1);
    key("Home");
    expect(hint(c)).toBe(t("hint.first"));
    // 换上新图后的第二帧记录切图耗时（不换图的 Home/End 不计）
    await decodeOk(1);
    await nextFrames(2);
    expect(switchStats().count).toBe(before + 1);
  });

  it("当前图未解码时先显示缩略图，解码完成后换成原图", async () => {
    const c = setup([1, 2, 3, 4]);
    act(() => useThumbs.getState().markReady([{ id: 2, v: "1-1" }], 320));
    openAt(1);
    await decodeOk(1);
    const full1 = c.querySelector(".stage img") as HTMLImageElement;
    const transform1 = full1.style.transform;

    key("ArrowRight");
    // 旧图不留在画面上，只有新图的缩略图，按原图像素尺寸与同一变换铺放
    expect(shown(c)).toEqual(["glance://localhost/thumb/2/320?v=1-1"]);
    const under = c.querySelector(".stage img") as HTMLImageElement;
    expect(under.classList.contains("stage-underlay")).toBe(true);
    expect(under.style.width).toBe("2000px");
    expect(under.style.height).toBe("1000px");
    expect(under.style.transform).toBe(transform1);

    await decodeOk(2);
    expect(shown(c)).toEqual([url(2)]);
    expect((c.querySelector(".stage img") as HTMLImageElement).style.transform).toBe(transform1);

    // 没有就绪缩略图时画面为空，不显示上一张
    key("ArrowRight");
    expect(current()).toBe(3);
    expect(shown(c)).toEqual([]);
  });

  it("快速连切：先完成的旧图解码不会被显示", async () => {
    const ids = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
    const c = setup(ids);
    openAt(1);
    await decodeOk(1);
    for (let i = 0; i < 5; i++) key("ArrowRight", { repeat: i > 0 });
    expect(current()).toBe(6);
    // 滚过去的预加载被丢弃（src 清空），只保留当前附近的
    for (const id of [2, 3]) expect(live(id).every((d) => d.img.getAttribute("src") === "")).toBe(true);
    const alive = new Set(decodes.filter((d) => d.img.getAttribute("src")).map((d) => d.url));
    expect(alive).toEqual(new Set([4, 5, 6, 7, 8].map(url)));

    // 旧图先完成解码：不显示
    await decodeOk(2, 3, 4, 5);
    expect(shown(c)).toEqual([]);
    await decodeOk(6);
    expect(shown(c)).toEqual([url(6)]);
    // 往回切到已解码的 5：立即换上
    key("ArrowLeft");
    expect(shown(c)).toEqual([url(5)]);
  });

  it("解码失败显示占位，仍可继续切换", async () => {
    const c = setup([1, 2, 3]);
    openAt(1);
    await decodeOk(1);
    key("ArrowRight");
    await decodeFail(2);
    expect(shown(c)).toEqual([]);
    expect(c.querySelector(".stage-unreadable")?.textContent).toBe(t("grid.unreadable"));
    key("ArrowRight");
    expect(current()).toBe(3);
    expect(c.querySelector(".stage-unreadable")).toBeNull();
    await decodeOk(3);
    expect(shown(c)).toEqual([url(3)]);
  });

  it("点击右侧箭头区域切到下一张；最后一张时右侧箭头不出现", async () => {
    const c = setup([1, 2, 3]);
    openAt(1);
    expect(c.querySelector(".stage-arrow-left")).toBeNull();
    fireEvent.click(c.querySelector(".stage-arrow-right")!);
    expect(current()).toBe(2);
    await decodeOk(2);
    const before = (c.querySelector(".stage img") as HTMLImageElement).style.transform;
    // 箭头区域上的双击不切换缩放
    const left = c.querySelector(".stage-arrow-left")!;
    fireEvent.pointerDown(left, { button: 0, buttons: 1 });
    fireEvent.pointerUp(left, { button: 0 });
    fireEvent.doubleClick(left);
    expect((c.querySelector(".stage img") as HTMLImageElement).style.transform).toBe(before);

    fireEvent.click(c.querySelector(".stage-arrow-right")!);
    expect(current()).toBe(3);
    expect(c.querySelector(".stage-arrow-right")).toBeNull();
    fireEvent.click(c.querySelector(".stage-arrow-left")!);
    expect(current()).toBe(2);
  });
  it("缩略图版本与条目当前版本不符时不垫底", async () => {
    const c = setup([1, 2, 3]);
    act(() => useThumbs.getState().markReady([{ id: 3, v: "1-1" }], 320));
    openAt(2);
    await decodeOk(2);
    // 3 被改写，新尺寸先到，新缩略图还没好
    rewrite(3, { w: 1000, h: 3000 });
    key("ArrowRight");
    expect(current()).toBe(3);
    expect(c.querySelector(".stage-underlay")).toBeNull();
    expect(shown(c)).toEqual([]);
    // 新版本的缩略图就绪后才垫
    act(() => useThumbs.getState().markReady([{ id: 3, v: "9-5" }], 320));
    expect(shown(c)).toEqual(["glance://localhost/thumb/3/320?v=9-5"]);
    await decodeOk(url2(3));
    expect(shown(c)).toEqual([url2(3)]);
  });

  it("删除当前图后，已预解码的下一张立即显示且不重新解码", async () => {
    const c = setup([1, 2, 3, 4]);
    openAt(2);
    await decodeOk(2, 3);
    expect(live(3).length).toBe(1);
    act(() => useCatalog.getState().apply({ type: "removed", generation: 1, ids: [2] }));
    expect(current()).toBe(3);
    expect(shown(c)).toEqual([url(3)]);
    expect(live(3).length).toBe(1);
    expect(live(3)[0].img.getAttribute("src")).toBe(url(3));
  });

  it("正在看的图被改写：新版本解码完成前保留旧图（旧尺寸、旧位置），之后换上并重新适应", async () => {
    const c = setup([1, 2, 3]);
    act(() => useThumbs.getState().markReady([{ id: 2, v: "1-1" }], 320));
    openAt(2);
    await decodeOk(2);
    const old = c.querySelector(".stage img") as HTMLImageElement;
    const before = { w: old.style.width, h: old.style.height, tf: old.style.transform };
    expect(before.w).toBe("2000px");

    rewrite(2, { w: 1000, h: 3000 });
    expect(c.querySelector(".stage img")).toBe(old);
    expect(shown(c)).toEqual([url(2)]);
    expect(old.style.width).toBe(before.w);
    expect(old.style.height).toBe(before.h);
    expect(old.style.transform).toBe(before.tf);
    expect(c.querySelector(".stage-underlay")).toBeNull();

    await decodeOk(url2(2));
    expect(shown(c)).toEqual([url2(2)]);
    const next = c.querySelector(".stage img") as HTMLImageElement;
    expect(next).not.toBe(old);
    expect(next.style.width).toBe("1000px");
    expect(next.style.height).toBe("3000px");
    // 800×600 里适应 1000×3000：0.2
    expect(next.style.transform).toMatch(/^translate\(300px(, 0px)?\) scale\(0\.2\)$/);
  });

  it("离开后再回到被改写的图：不保留旧图，按未命中处理", async () => {
    const c = setup([1, 2, 3]);
    openAt(2);
    await decodeOk(2);
    key("ArrowRight");
    expect(shown(c)).toEqual([]);
    rewrite(2);
    key("ArrowLeft");
    expect(current()).toBe(2);
    expect(shown(c)).toEqual([]);
    await decodeOk(url2(2));
    expect(shown(c)).toEqual([url2(2)]);
  });

  it("读不出的 HEIC 缺系统解码组件：问过原因后显示说明，不显示“无法读取”", async () => {
    vi.mocked(imageStatus).mockResolvedValue("noCodec");
    const c = setup([1, 2]);
    act(() => {
      useCatalog.getState().apply({ type: "batch", generation: 1, entries: [{ id: 2, relPath: "02.heic", size: 1, mtimeMs: 1 }] });
    });
    openAt(2);
    await decodeFail(2);
    await act(async () => {});
    expect(imageStatus).toHaveBeenCalledWith(2);
    expect(c.querySelector(".stage-unreadable")).toBeNull();
    // 测试里 IS_MAC 为真：HEIC 缺组件只给一般说明，没有按钮
    expect(c.querySelector(".stage-codec-text")?.textContent).toBe(t("codec.thumbTip"));
    expect(c.querySelector(".stage-codec button")).toBeNull();
    expect(c.querySelector(".topbar-edit")?.getAttribute("aria-disabled")).toBe("true");
  });

  it("正在看的图被改写且新版本读不出：显示占位", async () => {
    const c = setup([1, 2, 3]);
    openAt(2);
    await decodeOk(2);
    rewrite(2);
    expect(shown(c)).toEqual([url(2)]);
    await decodeFail(url2(2));
    expect(shown(c)).toEqual([]);
    expect(c.querySelector(".stage-unreadable")?.textContent).toBe(t("grid.unreadable"));
  });

  it("切图后还没画出就离开单张视图：这次切图不与之后的绘制配对", async () => {
    setup([1, 2, 3]);
    openAt(1);
    await decodeOk(1);
    await nextFrames(2);
    const before = switchStats().count;
    // 2 没有解码也没有缩略图：什么都没画出
    key("ArrowRight");
    key("Escape");
    openAt(1);
    await decodeOk(1);
    await nextFrames(2);
    expect(switchStats().count).toBe(before);
  });

  it("loopAtEnd 开启时，最后一张按 → 到第一张，不显示“已是最后一张”", () => {
    act(() => useSettings.setState({ settings: { ...DEFAULT_SETTINGS, loopAtEnd: true } }));
    const c = setup([1, 2, 3]);
    openAt(3);
    key("ArrowRight");
    expect(current()).toBe(1);
    expect(hint(c)).not.toBe(t("hint.last"));
    // Home / End 不受影响：已在第一张时仍然提示
    key("Home");
    expect(current()).toBe(1);
    expect(hint(c)).toBe(t("hint.first"));
  });

  it("loopAtEnd 开启时，第一张按 ← 到最后一张；跨分组照旧提示目录", () => {
    act(() => useSettings.setState({ settings: { ...DEFAULT_SETTINGS, loopAtEnd: true } }));
    const c = setup([1, 2, 3], { 3: "a" });
    openAt(1);
    key("ArrowLeft");
    expect(current()).toBe(3);
    expect(hint(c)).toBe("a");
    key("End");
    expect(current()).toBe(3);
    expect(hint(c)).toBe(t("hint.last"));
  });

  it("loopAtEnd 开启但只有一张图时，仍然提示到头", () => {
    act(() => useSettings.setState({ settings: { ...DEFAULT_SETTINGS, loopAtEnd: true } }));
    const c = setup([1]);
    openAt(1);
    key("ArrowRight");
    expect(current()).toBe(1);
    expect(hint(c)).toBe(t("hint.last"));
    key("ArrowLeft");
    expect(current()).toBe(1);
    expect(hint(c)).toBe(t("hint.first"));
  });
});

describe("对比篮来源的单张视图", () => {
  /** 目录里 1–5（2、4 在子目录 a），篮里依次是 2、4、5，从对比进入 2。 */
  function setupBasket() {
    const c = setup([1, 2, 3, 4, 5], { 2: "a", 4: "a" });
    act(() => {
      useBasket.getState().toggle([2, 4, 5]);
      useNav.getState().openCompare();
      useNav.getState().openSingle(2, "basket");
    });
    return c;
  }

  it("右方向键在篮内切换，不进入目录里的下一张；缩略图条与序号只算篮内", () => {
    const c = setupBasket();
    expect(c.querySelectorAll(".strip-item")).toHaveLength(3);
    expect(c.querySelector(".info-index")?.textContent).toBe("1 / 3");
    key("ArrowRight");
    expect(current()).toBe(4);
    expect(topView()).toEqual({ kind: "single", source: "basket", id: 4 });
    // 只有一个分组：不提示目录
    expect(hint(c)).toBeNull();
    key("ArrowRight");
    expect(current()).toBe(5);
    key("ArrowRight");
    expect(current()).toBe(5);
    expect(hint(c)).toBe(t("hint.last"));
    expect(c.querySelector(".info-index")?.textContent).toBe("3 / 3");
  });

  it("移出当前图后跳到下一张，最后一张移出后跳上一张，全空后单张与对比都退回网格", () => {
    setupBasket();
    act(() => void useBasket.getState().remove([2]));
    expect(current()).toBe(4);
    act(() => useNav.getState().setCurrent(5));
    act(() => void useBasket.getState().remove([5]));
    expect(current()).toBe(4);
    act(() => void useBasket.getState().remove([4]));
    expect(topView().kind).not.toBe("single");
    // 篮子空了：单张退回对比，对比随即也退回进入前的网格
    expect(topView()).toEqual({ kind: "grid" });
  });

  it("空格移出对比焦点那张，Esc 回到对比后焦点落到后一张", () => {
    const c = setupBasket();
    act(() => useCompareUi.getState().setFocus(2));
    key(" ");
    expect(useBasket.getState().order).toEqual([4, 5]);
    expect(current()).toBe(4);
    key("Escape");
    expect(topView()).toEqual({ kind: "compare" });
    expect(useCompareUi.getState().focus).toBe(4);
    expect(c.querySelector('.compare-cell[data-id="4"]')?.classList.contains("is-focus")).toBe(true);
  });

  it("当前图在篮里被标为缺失时同样跳走", () => {
    setupBasket();
    act(() => useBasket.setState({ missing: new Set([2]) }));
    expect(current()).toBe(4);
  });
});
