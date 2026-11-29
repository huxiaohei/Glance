import { useEffect, useRef, useState } from "react";
import { IS_MAC, formatKey } from "../../app/keys";
import { useSingleEntry } from "../../app/singleSource";
import { useImageList } from "../../app/useImageList";
import { dayKey, formatDay, wallMs } from "../../lib/shotTime";
import { t } from "../../i18n";
import type { FileId } from "../../ipc/types";
import { isEditing, useEditUi } from "../../stores/editUi";
import { useNav } from "../../stores/nav";
import { startRename, useRename } from "../../stores/rename";
import { useSingleUi } from "../../stores/singleUi";
import CompareButton from "../common/CompareButton";
import RenameInput from "../common/RenameInput";
import EditButton from "../edit/EditButton";
import { backToGrid, singleCommand } from "./singleCommands";

/** 切到另一个子目录时目录名高亮这么久。 */
const DIR_HIGHLIGHT_MS = 1000;

/** 指针按下不把焦点移到按钮上（否则空格 / 回车会再次触发它）；点击照常触发，Tab 聚焦后的键盘激活不受影响。 */
const keepFocus = (e: React.MouseEvent) => e.preventDefault();

/** 单张视图顶栏：返回按钮 + “子目录 / 文件名”。当前图所在目录与上一张不同时目录名高亮 1 秒。 */
export default function TopBar({ id }: { id: FileId }) {
  const entry = useSingleEntry(id);
  // 对比篮来源不提供改名（与 F2 一致）
  const notBasket = useNav((s) => {
    const top = s.stack[s.stack.length - 1];
    return !(top.kind === "single" && top.source === "basket");
  });
  // 编辑中也不改名（与 F2 在编辑中不响应一致）
  const editing = useEditUi(isEditing);
  const canRename = notBasket && !editing;
  const renaming = useRename((s) => s.id === id);
  const isFolder = useNav((s) => {
    const top = s.stack[s.stack.length - 1];
    return top.kind === "single" && top.source === "folder";
  });
  const byDay = useImageList().groupBy === "day" && isFolder;
  const dir = entry?.dir;
  // 按天分组时顶栏跟随的是日期：判断变化的值从目录换成日期（组键）
  const dayText = byDay && entry ? dayKey(wallMs(entry)) : undefined;
  const watched = byDay ? dayText : dir;

  // 值一时取不到（条目暂缺）时什么都不动：不覆盖上一次的值，也不清掉正在走的计时
  const [changed, setChanged] = useState(false);
  const prevDir = useRef<string | undefined>(watched);
  const prevByDay = useRef(byDay);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => {
    if (watched === undefined) return;
    const prev = prevDir.current;
    prevDir.current = watched;
    // 分组方式翻转（如拍摄时间读完）：记录的值换了种类，只更新记录，不算“变了”
    if (prevByDay.current !== byDay) {
      prevByDay.current = byDay;
      return;
    }
    if (prev === undefined || prev === watched) return;
    setChanged(true);
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setChanged(false), DIR_HIGHLIGHT_MS);
  }, [watched, byDay]);
  useEffect(() => () => clearTimeout(timer.current), []);

  const cmd = singleCommand("single.back");
  const tip = cmd ? `${t(cmd.title)} (${formatKey(cmd.keys[0], IS_MAC)})` : t("single.back");

  const infoOpen = useSingleUi((s) => s.infoOpen);
  const infoCmd = singleCommand("single.toggleInfo");
  const infoTip = infoCmd ? `${t(infoCmd.title)} (${formatKey(infoCmd.keys[0], IS_MAC)})` : t("details.title");

  return (
    <div className="single-topbar">
      <button type="button" className="topbar-back" title={tip} aria-label={t("single.back")} onMouseDown={keepFocus} onClick={backToGrid}>
        <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true">
          <path d="M15 5l-7 7 7 7" />
        </svg>
      </button>
      {entry && (
        <div className="topbar-path">
          {entry.dir !== "" && (
            <>
              <span className={`topbar-dir${changed && !byDay ? " dir-changed" : ""}`}>{entry.dir}</span>
              <span className="topbar-sep">/</span>
            </>
          )}
          {renaming ? (
            <RenameInput id={id} name={entry.name} />
          ) : (
            <span className="topbar-name" title={entry.name} onDoubleClick={canRename ? () => startRename(id) : undefined}>
              {entry.name}
            </span>
          )}
          {byDay && dayText && <span className={`topbar-day${changed ? " dir-changed" : ""}`}>{formatDay(dayText)}</span>}
        </div>
      )}
      <EditButton id={id} />
      <CompareButton />
      <button
        type="button"
        className={`topbar-info${infoOpen ? " active" : ""}`}
        title={infoTip}
        aria-label={t("details.title")}
        aria-pressed={infoOpen}
        onMouseDown={keepFocus}
        onClick={() => useSingleUi.getState().toggleInfo()}
      >
        <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true">
          <circle cx="12" cy="12" r="9" />
          <path d="M12 11v6M12 7.5v.5" />
        </svg>
      </button>
    </div>
  );
}
