import { useCallback, useEffect, type ComponentType } from "react";
import { createPortal } from "react-dom";
import { MAX_COLORS } from "../../app/colorCond";
import { useEyedropper } from "../../app/eyedropper";
import { clearSearch } from "../../app/searchActions";
import { t, type MessageKey } from "../../i18n";
import { chips, isEmpty, removeChip, type ChipKey } from "../../lib/searchQuery";
import { useFilterUi, type PopKey } from "../../stores/filterUi";
import { useSearch } from "../../stores/search";
import Chip from "./Chip";
import Popover from "./Popover";
import FormatPopover from "./popovers/FormatPopover";
import ColorPopover from "./popovers/ColorPopover";
import MorePopover from "./popovers/MorePopover";
import OrientPopover from "./popovers/OrientPopover";
import RatingPopover from "./popovers/RatingPopover";
import SizePopover from "./popovers/SizePopover";
import TagsPopover from "./popovers/TagsPopover";
import TimePopover from "./popovers/TimePopover";
import { useHasLibrary } from "./popovers/cond";
import { saveBlock } from "../../lib/smartScope";
import { useCatalog } from "../../stores/catalog";
import { useLibrary } from "../../stores/library";
import "./filter.css";

const POPOVERS: Record<PopKey, ComponentType> = {
  tags: TagsPopover,
  formats: FormatPopover,
  size: SizePopover,
  orient: OrientPopover,
  rating: RatingPopover,
  time: TimePopover,
  more: MorePopover,
  color: ColorPopover,
};

/** 未生效时显示的八项，按显示顺序。 */
const SLOTS: PopKey[] = ["tags", "color", "formats", "size", "orient", "rating", "time", "more"];

/** 胶囊属于哪个弹层；颜色与“相似”没有基础弹层。 */
function popOf(key: ChipKey): PopKey | null {
  if (key.startsWith("color:")) return "color";
  if (key === "similar") return null;
  if (key === "tags" || key === "formats" || key === "orient" || key === "rating" || key === "time") return key;
  if (key === "size.short" || key === "size.long") return "size";
  return "more";
}

interface Props {
  /** 保存为智能文件夹（名字对话框在 app/smartActions）。 */
  onSaveSmart?(): void;
  /** 正在编辑智能文件夹时的“更新”。 */
  onUpdateSmart?(): void;
}

/**
 * 工具栏下面的筛选条（设计 10.2）：有条件、或按过 Mod+F、或搜索框有字时出现。
 * 生效的条件是蓝底胶囊（点开弹层、✕ 去掉），没生效的是虚线“＋ 格式”等；右端“清除”“保存为智能文件夹”“更新”。
 */
export default function FilterBar({ onSaveSmart, onUpdateSmart }: Props) {
  const query = useSearch((s) => s.query);
  const barOpen = useSearch((s) => s.barOpen);
  const editingSmart = useSearch((s) => s.editingSmart);
  const hasLib = useHasLibrary();
  const root = useCatalog((s) => s.root);
  const rootLibs = useLibrary((s) => s.rootLibs);
  const block = saveBlock(query, root, rootLibs);
  const blockHint = block === "similar" ? t("filter.saveSmartSimilar") : block === "outside" ? t("filter.saveSmartOutside") : undefined;
  const open = useFilterUi((s) => s.open);
  const picking = useEyedropper((s) => s.active);
  const visible = barOpen || !isEmpty(query);

  // 筛选条收起（清除等）时弹层跟着收起，免得它的“只认 Esc”状态留着
  useEffect(() => {
    if (!visible) {
      useFilterUi.getState().close();
      useEyedropper.setState({ active: false });
    }
  }, [visible]);
  useEffect(() => () => useFilterUi.getState().close(), []);
  const close = useCallback(() => useFilterUi.getState().close(), []);

  if (!visible) return null;

  const active = chips(query);
  const activePops = new Set(active.map((c) => popOf(c.key)));
  // 颜色可以有几个：index 是点的哪个颜色胶囊（“＋ 颜色”没有）
  const toggle = (pop: PopKey, el: HTMLElement, index?: number) => {
    const ui = useFilterUi.getState();
    if (ui.open?.pop === pop && ui.open.index === index) return ui.close();
    const r = el.getBoundingClientRect();
    ui.show(pop, { x: r.left, y: r.bottom + 6 }, index);
  };
  const onOpen = (pop: PopKey | null, el: HTMLElement, index?: number) => {
    if (pop) toggle(pop, el, index);
  };
  const nameOf = (p: PopKey) => t(`filter.name.${p}` as MessageKey);
  const Body = open ? POPOVERS[open.pop] : null;
  const colorCount = query.colors?.length ?? 0;

  return (
    <div className="filter-bar" role="toolbar" aria-label={t("filter.bar")}>
      <div className="filter-chips">
        {active.map((c) => {
          const pop = popOf(c.key);
          const index = c.key.startsWith("color:") ? Number(c.key.slice(6)) : undefined;
          return (
            <Chip
              key={c.key}
              active
              label={c.label}
              color={c.color}
              open={!!pop && open?.pop === pop && open.index === index}
              onOpen={(el) => onOpen(pop, el, index)}
              onRemove={() => useSearch.getState().setQuery(removeChip(useSearch.getState().query, c.key))}
            />
          );
        })}
        {SLOTS.filter((p) => (hasLib || (p !== "tags" && p !== "rating")) && (p === "color" || !activePops.has(p))).map((p) => (
          <Chip
            key={p}
            active={false}
            label={t("filter.add", { name: nameOf(p) })}
            open={open?.pop === p && open.index === undefined}
            disabled={p === "color" && colorCount >= MAX_COLORS}
            onOpen={(el) => onOpen(p, el)}
          />
        ))}
      </div>
      <div className="filter-actions">
        {picking && <span className="filter-note" role="status">{t("filter.color.eyedropperHint")}</span>}
        <button type="button" className="filter-link" onClick={() => void clearSearch()}>{t("filter.clear")}</button>
        {editingSmart !== null && (
          <button type="button" className="filter-link" disabled={block !== null} title={blockHint} onClick={onUpdateSmart}>
            {t("filter.update")}
          </button>
        )}
        <button
          type="button"
          className="filter-link"
          disabled={block !== null}
          title={blockHint}
          onClick={onSaveSmart}
        >
          {t("filter.saveSmart")}
        </button>
      </div>
      {open && Body && createPortal(
        <Popover key={`${open.pop}:${open.index ?? ""}`} label={nameOf(open.pop)} anchor={open.anchor} onClose={close}>
          <Body />
        </Popover>,
        document.body,
      )}
    </div>
  );
}
