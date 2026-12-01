// @vitest-environment jsdom
import { act, fireEvent, render } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { annotOpenSource } from "../../ipc/api";
import { t } from "../../i18n";
import SourceGroup from "./SourceGroup";

vi.mock("../../ipc/api");

const source = {
  page: "https://www.artstation.com/artwork/abc?x=1",
  title: "Cyber Ronin — 概念设定集",
  image: "https://cdn.example.com/a.jpg",
  collectedMs: Date.UTC(2026, 11, 2, 6, 32),
};

beforeEach(() => {
  vi.mocked(annotOpenSource).mockReset();
  vi.mocked(annotOpenSource).mockResolvedValue(true);
});

describe("SourceGroup", () => {
  it("有来源时显示标题、域名与收集时间；点域名交给后端打开", async () => {
    const { container } = render(<SourceGroup id={4} source={source} />);
    const text = container.textContent!;
    expect(text).toContain(t("details.group.source"));
    expect(text).toContain("Cyber Ronin — 概念设定集");
    expect(text).toContain("www.artstation.com");
    expect(text).toContain(t("annot.source.collected", { time: "" }).trim());
    const link = container.querySelector<HTMLButtonElement>(".source-link")!;
    await act(async () => void fireEvent.click(link));
    expect(annotOpenSource).toHaveBeenCalledWith(4);
  });

  it("没有来源时整组不渲染", () => {
    const { container } = render(<SourceGroup id={4} source={null} />);
    expect(container.innerHTML).toBe("");
  });
});
