// @vitest-environment jsdom
import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import { t } from "../../i18n";
import { useListView } from "../../stores/listView";
import GroupHeader from "./GroupHeader";

beforeEach(() => {
  useListView.setState({ collapsed: new Set() });
});

describe("GroupHeader", () => {
  it("按天：显示日期文字与张数", () => {
    render(<GroupHeader groupKey="2026-11-03" groupBy="day" total={42} collapsed={false} />);
    expect(screen.getByText(t("date.day", { y: 2026, mon: t("date.month.11"), d: 3 }))).toBeTruthy();
    expect(screen.getByText(t("grid.count", { n: 42 }))).toBeTruthy();
  });

  it("按目录：空键显示根目录", () => {
    render(<GroupHeader groupKey="" groupBy="dir" total={3} collapsed={false} />);
    expect(screen.getByText(t("grid.rootGroup"))).toBeTruthy();
  });

  it("点标题用组键折叠", () => {
    const { container } = render(<GroupHeader groupKey="2026-11-03" groupBy="day" total={42} collapsed={false} />);
    fireEvent.click(container.querySelector(".group-header")!);
    expect(useListView.getState().collapsed.has("2026-11-03")).toBe(true);
  });
});
