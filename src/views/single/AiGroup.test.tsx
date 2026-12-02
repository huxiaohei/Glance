// @vitest-environment jsdom
import { act, fireEvent, render } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { t } from "../../i18n";
import AiGroup from "./AiGroup";

const write = vi.fn(() => Promise.resolve());
beforeEach(() => {
  write.mockClear();
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: write } });
});

const long = ["a", "b", "c", "d", "e"].join("\n");

describe("AiGroup", () => {
  it("没有 ai 时整组不出现", () => {
    const { container } = render(<AiGroup ai={undefined} />);
    expect(container.innerHTML).toBe("");
  });

  it("显示工具名，提示词默认只显示前 3 行，可展开", () => {
    const { container } = render(<AiGroup ai={{ tool: "comfyui", prompt: long, negative: null }} />);
    expect(container.textContent).toContain("ComfyUI");
    const box = container.querySelector<HTMLElement>(".ai-prompt")!;
    expect(box.classList.contains("clamped")).toBe(true);
    fireEvent.click(container.querySelector(".ai-more")!);
    expect(box.classList.contains("clamped")).toBe(false);
  });

  it("短提示词没有展开按钮", () => {
    const { container } = render(<AiGroup ai={{ tool: "webui", prompt: "a cat", negative: null }} />);
    expect(container.querySelector(".ai-more")).toBeNull();
    expect(container.textContent).toContain("Stable Diffusion WebUI");
  });

  it("点复制把提示词写进剪贴板", async () => {
    const { getByText } = render(<AiGroup ai={{ tool: "webui", prompt: "a cat", negative: "bad" }} />);
    await act(async () => void fireEvent.click(getByText(t("details.ai.copy"))));
    expect(write).toHaveBeenCalledWith("a cat");
  });
});
