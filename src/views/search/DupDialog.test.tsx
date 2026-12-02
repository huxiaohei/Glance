// @vitest-environment jsdom
import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { t } from "../../i18n";
import { openDupDialog, useDupDialog } from "../../stores/dupDialog";
import { useSettings } from "../../stores/settings";

const enterDupSession = vi.fn();
vi.mock("../../app/searchActions", () => ({ enterDupSession: (...a: unknown[]) => enterDupSession(...a) }));

const { default: DupDialog } = await import("./DupDialog");

beforeEach(() => {
  enterDupSession.mockReset();
  useDupDialog.setState({ lib: null });
  useSettings.setState({ open: false });
});

describe("DupDialog", () => {
  it("没有目标库时不显示", () => {
    const { container } = render(<DupDialog />);
    expect(container.firstChild).toBeNull();
  });

  it("“完全相同”调用 exact 并关闭", () => {
    openDupDialog({ id: 3, name: "素材" });
    render(<DupDialog />);
    expect(screen.getByText(t("dup.target", { name: "素材" }))).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: new RegExp(t("dup.exact")) }));
    expect(enterDupSession).toHaveBeenCalledWith(3, "exact");
    expect(useDupDialog.getState().lib).toBeNull();
  });

  it("“几乎相同”调用 near；从设置里打开时同时收起设置", () => {
    useSettings.setState({ open: true });
    openDupDialog({ id: 4, name: "图库" });
    render(<DupDialog />);
    fireEvent.click(screen.getByRole("button", { name: new RegExp(t("dup.near")) }));
    expect(enterDupSession).toHaveBeenCalledWith(4, "near");
    expect(useSettings.getState().open).toBe(false);
  });

  it("取消只关闭，不开始查找", () => {
    openDupDialog({ id: 3, name: "素材" });
    render(<DupDialog />);
    fireEvent.click(screen.getByRole("button", { name: t("dup.close") }));
    expect(enterDupSession).not.toHaveBeenCalled();
    expect(useDupDialog.getState().lib).toBeNull();
  });
});
