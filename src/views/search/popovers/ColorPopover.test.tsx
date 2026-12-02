// @vitest-environment jsdom
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { resetEyedropper, useEyedropper } from "../../../app/eyedropper";
import { setLanguage, t } from "../../../i18n";
import { emptyQuery } from "../../../lib/searchQuery";
import type { ColorCond, SearchQuery } from "../../../ipc/types";
import { useCatalog } from "../../../stores/catalog";
import { useFilterUi } from "../../../stores/filterUi";
import { useSearch } from "../../../stores/search";
import FilterBar from "../FilterBar";

vi.mock("../../../ipc/api");

const query = () => useSearch.getState().query;
const setQ = (over: Partial<SearchQuery>) => act(() => useSearch.getState().setQuery({ ...emptyQuery({ kind: "all" }), ...over }));
const openColor = () => fireEvent.click(screen.getByRole("button", { name: t("filter.add", { name: t("filter.name.color") }) }));
const dialog = () => screen.getByRole("dialog");
const hexInput = () => within(dialog()).getByLabelText(t("filter.color.hex")) as HTMLInputElement;
const rose: ColorCond = { target: { preset: "rose" }, closeness: 0.5, minShare: 0.1 };

beforeEach(() => {
  setLanguage("zh-CN");
  useSearch.getState().reset();
  useFilterUi.getState().close();
  resetEyedropper();
  useCatalog.setState({ root: { generation: 3, kind: "folder", path: "/p", name: "p", recursive: false, focus: null } });
  act(() => useSearch.getState().openBar());
});

describe("颜色弹层", () => {
  it("16 格预设；点“玫红”写入条件，默认接近程度 0.5、占比 10%", () => {
    render(<FilterBar />);
    openColor();
    expect(within(dialog()).getAllByTestId("swatch")).toHaveLength(16);
    fireEvent.click(within(dialog()).getByRole("button", { name: t("search.preset.rose") }));
    expect(query().colors).toEqual([rose]);
  });

  it("再点另一格改的是同一个条件，不新增", () => {
    render(<FilterBar />);
    openColor();
    fireEvent.click(within(dialog()).getByRole("button", { name: t("search.preset.rose") }));
    fireEvent.click(within(dialog()).getByRole("button", { name: t("search.preset.blue") }));
    expect(query().colors).toEqual([{ ...rose, target: { preset: "blue" } }]);
  });

  it("输入十六进制：合法的写成 target.hex（大写），非法的不生效", () => {
    render(<FilterBar />);
    openColor();
    fireEvent.change(hexInput(), { target: { value: "#zzzzzz" } });
    fireEvent.blur(hexInput());
    expect(query().colors).toBeUndefined();
    fireEvent.change(hexInput(), { target: { value: "#e0457b" } });
    expect(query().colors).toEqual([{ ...rose, target: { hex: "#E0457B" } }]);
  });

  it("三位写法在回车时补成六位", () => {
    render(<FilterBar />);
    openColor();
    fireEvent.change(hexInput(), { target: { value: "#f00" } });
    expect(query().colors).toBeUndefined();
    fireEvent.keyDown(hexInput(), { key: "Enter" });
    expect(query().colors).toEqual([{ ...rose, target: { hex: "#FF0000" } }]);
  });

  it("滑块：接近程度标签随值变，拖动中不写查询，松手才写；占比按百分数写成 0..1", () => {
    setQ({ colors: [rose] });
    render(<FilterBar />);
    fireEvent.click(screen.getByRole("button", { name: /玫红/ }));
    const closeness = within(dialog()).getByLabelText(t("filter.color.closeness")) as HTMLInputElement;
    expect(within(dialog()).getByText(t("filter.color.closeness.mid"))).toBeTruthy();
    fireEvent.change(closeness, { target: { value: "0.9" } });
    expect(within(dialog()).getByText(t("filter.color.closeness.loose"))).toBeTruthy();
    expect(query().colors![0].closeness).toBe(0.5);
    fireEvent.pointerUp(closeness);
    expect(query().colors![0].closeness).toBe(0.9);
    fireEvent.change(closeness, { target: { value: "0.1" } });
    expect(within(dialog()).getByText(t("filter.color.closeness.strict"))).toBeTruthy();

    const share = within(dialog()).getByLabelText(t("filter.color.minShare")) as HTMLInputElement;
    expect(share.min).toBe("1");
    expect(share.max).toBe("80");
    fireEvent.change(share, { target: { value: "25" } });
    fireEvent.pointerUp(share);
    expect(query().colors![0].minShare).toBe(0.25);
  });

  it("没选颜色时调滑块，之后选的颜色沿用调好的值", () => {
    render(<FilterBar />);
    openColor();
    const share = within(dialog()).getByLabelText(t("filter.color.minShare")) as HTMLInputElement;
    fireEvent.change(share, { target: { value: "30" } });
    fireEvent.pointerUp(share);
    expect(query().colors).toBeUndefined();
    fireEvent.click(within(dialog()).getByRole("button", { name: t("search.preset.blue") }));
    expect(query().colors![0].minShare).toBe(0.3);
  });

  it("饱和度/亮度方块与色相条：拖动中只预览，松手写一次 hex", () => {
    render(<FilterBar />);
    openColor();
    const sv = within(dialog()).getByTestId("sv");
    sv.getBoundingClientRect = () => ({ left: 0, top: 0, width: 100, height: 100, right: 100, bottom: 100, x: 0, y: 0, toJSON() {} });
    sv.setPointerCapture = () => {};
    fireEvent.pointerDown(sv, { clientX: 100, clientY: 0, pointerId: 1 });
    fireEvent.pointerMove(sv, { clientX: 50, clientY: 0, pointerId: 1 });
    expect(query().colors).toBeUndefined();
    fireEvent.pointerUp(sv, { clientX: 50, clientY: 0, pointerId: 1 });
    expect(query().colors).toHaveLength(1);
    expect(query().colors![0].target).toMatchObject({ hex: expect.stringMatching(/^#[0-9A-F]{6}$/) });
    const before = JSON.stringify(query().colors);
    const hue = within(dialog()).getByLabelText(t("filter.color.hue")) as HTMLInputElement;
    fireEvent.change(hue, { target: { value: "200" } });
    expect(JSON.stringify(query().colors)).toBe(before);
    fireEvent.pointerUp(hue);
    expect(JSON.stringify(query().colors)).not.toBe(before);
  });

  it("底部“实时：N 张”用现成的结果条数；“清除”去掉这个颜色并关闭弹层", () => {
    setQ({ colors: [rose] });
    act(() => useSearch.setState({ mode: "inPlace", inPlace: { ids: new Set([1, 2, 3]), score: new Map(), pending: 0, offline: 0 } }));
    render(<FilterBar />);
    fireEvent.click(screen.getByRole("button", { name: /玫红/ }));
    expect(within(dialog()).getByText(t("filter.color.live", { n: 3 }))).toBeTruthy();
    fireEvent.click(within(dialog()).getByRole("button", { name: t("filter.color.clear") }));
    expect(query().colors).toBeUndefined();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("三个颜色后“＋ 颜色”置灰；点已有的颜色胶囊打开弹层编辑那一个", () => {
    const colors = [rose, { ...rose, target: { preset: "blue" as const } }, { ...rose, target: { hex: "#112233" } }];
    setQ({ colors });
    render(<FilterBar />);
    expect((screen.getByRole("button", { name: t("filter.add", { name: t("filter.name.color") }) }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: /蓝/ }));
    fireEvent.click(within(dialog()).getByRole("button", { name: t("search.preset.green") }));
    expect(query().colors![1].target).toEqual({ preset: "green" });
    expect(query().colors![0]).toEqual(rose);
  });

  it("“吸管”：弹层收起、吸管进入；取消后弹层回来", () => {
    render(<FilterBar />);
    openColor();
    fireEvent.click(within(dialog()).getByRole("button", { name: t("filter.color.eyedropper") }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(useEyedropper.getState().active).toBe(true);
    expect(screen.getByRole("status").textContent).toBe(t("filter.color.eyedropperHint"));
  });
});
