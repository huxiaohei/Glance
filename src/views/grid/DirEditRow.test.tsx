// @vitest-environment jsdom
import { act, fireEvent, render } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

vi.mock("../../ipc/api");

import { t } from "../../i18n";
import DirEditRow from "./DirEditRow";

const setup = (onCommit = vi.fn(async () => null as never), onCancel = vi.fn()) => {
  const r = render(<DirEditRow initial="新建文件夹" depth={1} onCommit={onCommit} onCancel={onCancel} />);
  const input = r.container.querySelector("input") as HTMLInputElement;
  return { ...r, input, onCommit, onCancel };
};

describe("DirEditRow", () => {
  it("自动聚焦并全选初值，Enter 提交", async () => {
    const { input, onCommit, onCancel } = setup();
    expect(document.activeElement).toBe(input);
    expect(input.selectionStart).toBe(0);
    expect(input.selectionEnd).toBe(input.value.length);
    fireEvent.change(input, { target: { value: "风景" } });
    await act(async () => { fireEvent.keyDown(input, { key: "Enter" }); });
    expect(onCommit).toHaveBeenCalledWith("风景");
    expect(onCancel).not.toHaveBeenCalled();
  });

  it("Esc 取消，不提交", () => {
    const { input, onCommit, onCancel } = setup();
    fireEvent.keyDown(input, { key: "Escape" });
    expect(onCancel).toHaveBeenCalledTimes(1);
    expect(onCommit).not.toHaveBeenCalled();
  });

  it("失焦：为空取消，非空提交", async () => {
    const a = setup();
    fireEvent.change(a.input, { target: { value: "  " } });
    fireEvent.blur(a.input);
    expect(a.onCancel).toHaveBeenCalledTimes(1);
    expect(a.onCommit).not.toHaveBeenCalled();
    a.unmount();
    const b = setup();
    await act(async () => { fireEvent.blur(b.input); });
    expect(b.onCommit).toHaveBeenCalledWith("新建文件夹");
  });

  it("onCommit 返回 exists 时显示“已有同名文件夹”并保持编辑", async () => {
    const { input, container, onCancel } = setup(vi.fn(async () => "exists" as never));
    await act(async () => { fireEvent.keyDown(input, { key: "Enter" }); });
    expect(container.textContent).toContain(t("fs.err.existsDir"));
    expect(container.querySelector("input")).not.toBeNull();
    expect(onCancel).not.toHaveBeenCalled();
    // 再改字，错误消失
    fireEvent.change(input, { target: { value: "x" } });
    expect(container.textContent).not.toContain(t("fs.err.existsDir"));
  });
});
