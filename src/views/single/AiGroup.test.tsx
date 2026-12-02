// @vitest-environment jsdom
import { act, fireEvent, render } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { clipboardCopyAiPrompt } from "../../ipc/api";
import { useToast } from "../../stores/toast";
import { t } from "../../i18n";
import AiGroup from "./AiGroup";

vi.mock("../../ipc/api");
beforeEach(() => {
  vi.mocked(clipboardCopyAiPrompt).mockReset();
  vi.mocked(clipboardCopyAiPrompt).mockResolvedValue();
  useToast.setState({ current: null });
});

const long = ["a", "b", "c", "d", "e"].join("\n");

describe("AiGroup", () => {
  it("没有 ai 时整组不出现", () => {
    const { container } = render(<AiGroup id={7} ai={undefined} />);
    expect(container.innerHTML).toBe("");
  });

  it("显示工具名，提示词默认只显示前 3 行，可展开", () => {
    const { container } = render(<AiGroup id={7} ai={{ tool: "comfyui", prompt: long, negative: null }} />);
    expect(container.textContent).toContain("ComfyUI");
    const box = container.querySelector<HTMLElement>(".ai-prompt")!;
    expect(box.classList.contains("clamped")).toBe(true);
    fireEvent.click(container.querySelector(".ai-more")!);
    expect(box.classList.contains("clamped")).toBe(false);
  });

  it("短提示词没有展开按钮", () => {
    const { container } = render(<AiGroup id={7} ai={{ tool: "webui", prompt: "a cat", negative: null }} />);
    expect(container.querySelector(".ai-more")).toBeNull();
    expect(container.textContent).toContain("Stable Diffusion WebUI");
  });

  it("点复制把提示词写进剪贴板", async () => {
    const { getByText } = render(<AiGroup id={7} ai={{ tool: "webui", prompt: "a cat", negative: "bad" }} />);
    await act(async () => void fireEvent.click(getByText(t("details.ai.copy"))));
    expect(clipboardCopyAiPrompt).toHaveBeenCalledWith(7);
    expect(useToast.getState().current?.text).toBe(t("details.ai.copied"));
  });

  it("后端报错时提示复制失败", async () => {
    vi.mocked(clipboardCopyAiPrompt).mockRejectedValue("notFound");
    const { getByText } = render(<AiGroup id={7} ai={{ tool: "webui", prompt: "a cat", negative: null }} />);
    await act(async () => void fireEvent.click(getByText(t("details.ai.copy"))));
    expect(useToast.getState().current?.text).toBe(t("details.ai.copyFailed"));
  });
});
