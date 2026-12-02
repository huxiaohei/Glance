import { useState } from "react";
import { clipboardCopyAiPrompt } from "../../ipc/api";
import { t } from "../../i18n";
import type { AiInfo, FileId } from "../../ipc/types";
import { showToast } from "../../stores/toast";

const PREVIEW_LINES = 3;

async function copyPrompt(id: FileId): Promise<void> {
  try {
    await clipboardCopyAiPrompt(id);
    showToast({ text: t("details.ai.copied") });
  } catch {
    showToast({ text: t("details.ai.copyFailed") });
  }
}

/** “AI 生图信息”组：右侧“工具名 · 复制”，提示词默认只显示前 3 行、可展开；没有 ai 时整组不出现。 */
export default function AiGroup({ id, ai }: { id: FileId; ai: AiInfo | undefined }) {
  const [open, setOpen] = useState(false);
  if (!ai) return null;
  const long = ai.prompt.split("\n").length > PREVIEW_LINES || ai.prompt.length > 160;
  return (
    <section className="details-group">
      <h3 className="details-title details-title-row">
        <span>{t("details.group.ai")}</span>
        <span className="details-title-aside">
          {t(`details.ai.tool.${ai.tool}`)} ·{" "}
          <button type="button" className="ai-copy" onClick={() => void copyPrompt(id)}>
            {t("details.ai.copy")}
          </button>
        </span>
      </h3>
      <p className={open || !long ? "ai-prompt" : "ai-prompt clamped"}>{ai.prompt}</p>
      {long && (
        <button type="button" className="ai-more" onClick={() => setOpen(!open)}>
          {t(open ? "details.ai.less" : "details.ai.more")}
        </button>
      )}
    </section>
  );
}
