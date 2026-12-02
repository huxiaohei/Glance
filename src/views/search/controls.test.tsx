// @vitest-environment jsdom
import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import Segmented from "./Segmented";
import Slider from "./Slider";

describe("Segmented", () => {
  it("是 radiogroup，点选项回调值，当前项 aria-checked", () => {
    const onChange = vi.fn();
    render(<Segmented label="m" value="a" options={[{ value: "a", label: "甲" }, { value: "b", label: "乙" }]} onChange={onChange} />);
    expect(screen.getByRole("radio", { name: "甲" }).getAttribute("aria-checked")).toBe("true");
    fireEvent.click(screen.getByRole("radio", { name: "乙" }));
    expect(onChange).toHaveBeenCalledWith("b");
  });
});

describe("Slider", () => {
  it("拖动时只更新显示（onInput），松手 / 失焦 / 键盘抬起才 onCommit", () => {
    const onChange = vi.fn();
    const onCommit = vi.fn();
    render(<Slider label="s" min={0} max={100} value={10} onChange={onChange} onCommit={onCommit} />);
    const el = screen.getByRole("slider");
    fireEvent.change(el, { target: { value: "40" } });
    fireEvent.change(el, { target: { value: "50" } });
    expect(onChange).toHaveBeenCalledTimes(2);
    expect(onCommit).not.toHaveBeenCalled();
    fireEvent.pointerUp(el);
    expect(onCommit).toHaveBeenCalledWith(50);
    fireEvent.change(el, { target: { value: "60" } });
    fireEvent.keyUp(el, { key: "ArrowRight" });
    expect(onCommit).toHaveBeenLastCalledWith(60);
    fireEvent.change(el, { target: { value: "70" } });
    fireEvent.blur(el);
    expect(onCommit).toHaveBeenLastCalledWith(70);
  });

  it("没有改动时松手不重复提交", () => {
    const onCommit = vi.fn();
    render(<Slider label="s" min={0} max={100} value={10} onChange={() => {}} onCommit={onCommit} />);
    fireEvent.pointerUp(screen.getByRole("slider"));
    expect(onCommit).not.toHaveBeenCalled();
  });
});
