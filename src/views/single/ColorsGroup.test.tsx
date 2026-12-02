// @vitest-environment jsdom
import { act, fireEvent, render } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { searchFeatures } from "../../ipc/api";
import { t } from "../../i18n";
import { useNav } from "../../stores/nav";
import { useSearch } from "../../stores/search";
import ColorsGroup from "./ColorsGroup";

vi.mock("../../ipc/api");

const feat = {
  colors: [
    { hex: "#CC3344", share: 0.5 },
    { hex: "#112233", share: 0.25 },
  ],
  alphaShare: 0,
};

beforeEach(() => {
  vi.mocked(searchFeatures).mockReset();
  useSearch.getState().reset();
  useNav.getState().reset();
});

describe("ColorsGroup", () => {
  it("显示按占比的色段与百分比，标题右侧有提示", async () => {
    vi.mocked(searchFeatures).mockResolvedValue(feat);
    const { container } = render(<ColorsGroup id={1} />);
    await act(async () => {});
    const swatches = container.querySelectorAll<HTMLButtonElement>(".color-seg");
    expect(swatches).toHaveLength(2);
    expect(swatches[0].style.flexGrow).toBe("0.5");
    expect(container.textContent).toContain("50%");
    expect(container.textContent).toContain("25%");
    expect(container.textContent).toContain(t("details.group.colors"));
    expect(container.textContent).toContain(t("details.colors.hint"));
  });

  it("没有特征时整组不出现", async () => {
    vi.mocked(searchFeatures).mockResolvedValue(null);
    const { container } = render(<ColorsGroup id={1} />);
    await act(async () => {});
    expect(container.innerHTML).toBe("");
  });

  it("点色块加颜色条件并回到网格搜索", async () => {
    vi.mocked(searchFeatures).mockResolvedValue(feat);
    const reset = vi.spyOn(useNav.getState(), "reset");
    const { container } = render(<ColorsGroup id={1} />);
    await act(async () => {});
    fireEvent.click(container.querySelector(".color-seg")!);
    const c = useSearch.getState().query.colors![0];
    expect(c).toEqual({ target: { hex: "#CC3344" }, closeness: 0.5, minShare: 0.1 });
    expect(useSearch.getState().query.scope).toEqual({ kind: "folder" });
    expect(reset).toHaveBeenCalled();
  });

  it("换图后迟到的上一张结果不显示", async () => {
    let late!: (v: typeof feat) => void;
    vi.mocked(searchFeatures).mockImplementationOnce(() => new Promise((r) => (late = r)));
    vi.mocked(searchFeatures).mockResolvedValueOnce({ colors: [{ hex: "#00FF00", share: 1 }], alphaShare: 0 });
    const { container, rerender } = render(<ColorsGroup id={1} />);
    rerender(<ColorsGroup id={2} />);
    await act(async () => {});
    await act(async () => late(feat));
    expect(container.querySelectorAll(".color-seg")).toHaveLength(1);
    expect(container.textContent).toContain("100%");
  });
});
