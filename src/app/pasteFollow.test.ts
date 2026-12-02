import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { FileId } from "../ipc/types";
import { dayKey } from "../lib/shotTime";
import { useCatalog } from "../stores/catalog";
import { useGridCtx } from "../stores/gridCtx";
import { useListView } from "../stores/listView";
import { useNav } from "../stores/nav";
import { useSelection } from "../stores/selection";
import { onPasted } from "./paste";
import { beginFollow, FOLLOW_MS, followInSingle, isFollowing, startPasteFollow, stepFollow, stopFollow } from "./pasteFollow";
import { getImageList } from "./useImageList";

vi.mock("../ipc/api");
vi.mock("./paste", () => ({ onPasted: vi.fn() }));

const DAY = 86400000;
const reveal = vi.fn<(id: FileId) => void>();
const toggleOrig = useListView.getState().toggleCollapsed;
const toggle = vi.fn(toggleOrig);

const w = (id: number, relPath = `${id}.png`) => ({ id, relPath, size: 1, mtimeMs: 1 });
const batch = (...entries: ReturnType<typeof w>[]) =>
  useCatalog.getState().apply({ type: "batch", generation: 1, entries });
/** 模拟 GridView 的一次布局变化：用当前的条目与列表走一步。 */
const step = () => {
  useGridCtx.setState({ list: getImageList() });
  stepFollow(useCatalog.getState().entries, getImageList());
};
const sel = () => useSelection.getState();

beforeEach(() => {
  vi.useFakeTimers();
  useCatalog.getState().reset();
  useNav.getState().reset();
  useSelection.getState().clear();
  useListView.setState({
    sort: "name", fallbackSort: "name", groupBy: "dir", includeSubdirs: true, dirFilter: null,
    collapsed: new Set(), collapsedFor: "dir", toggleCollapsed: toggle,
  });
  useGridCtx.setState({ reveal });
  reveal.mockClear();
  toggle.mockClear();
  useCatalog.getState().begin({ generation: 1, kind: "folder", path: "/r", name: "r", recursive: true, focus: null });
  batch(w(1), w(2));
  useCatalog.getState().apply({ type: "done", generation: 1, total: 2 });
});

afterEach(() => {
  stopFollow();
  vi.runOnlyPendingTimers();
  vi.useRealTimers();
  useListView.setState({ toggleCollapsed: toggleOrig });
});

describe("stepFollow", () => {
  it("条目先于命令应答到达：beginFollow 当时就选中并 reveal，不等定时器", () => {
    batch(w(10));
    useGridCtx.setState({ list: getImageList() });
    beginFollow([10]);
    expect([...sel().ids]).toEqual([10]);
    expect(sel().focus).toBe(10);
    expect(reveal).toHaveBeenCalledTimes(1);
    expect(reveal).toHaveBeenCalledWith(10);
    expect(isFollowing()).toBe(true);
  });

  it("条目没到齐：选中不变，不 reveal", () => {
    beginFollow([10, 11, 12]);
    batch(w(10), w(11));
    step();
    expect(sel().ids.size).toBe(0);
    expect(reveal).not.toHaveBeenCalled();
  });

  it("到齐：恰选中这 3 个，焦点与锚点是第一个，reveal 第一个一次", () => {
    beginFollow([12, 10, 11]);
    batch(w(10), w(11), w(12));
    step();
    expect([...sel().ids].sort()).toEqual([10, 11, 12]);
    expect(sel().focus).toBe(12);
    expect(sel().anchor).toBe(12);
    expect(reveal).toHaveBeenCalledTimes(1);
    expect(reveal).toHaveBeenCalledWith(12);
    expect(isFollowing()).toBe(true);
  });

  it("之后布局再变：又 reveal，选中不重设", () => {
    beginFollow([10, 11]);
    batch(w(10), w(11));
    step();
    const first = sel().ids;
    step();
    expect(reveal).toHaveBeenCalledTimes(2);
    expect(reveal).toHaveBeenLastCalledWith(10);
    expect(sel().ids).toBe(first);
  });

  it("用户改了选中：不再 reveal，停止跟随，选中保持用户的", () => {
    beginFollow([10, 11]);
    batch(w(10), w(11));
    step();
    reveal.mockClear();
    useSelection.getState().set({ ids: new Set([11]), focus: 11, anchor: 11 });
    step();
    expect(reveal).not.toHaveBeenCalled();
    expect(isFollowing()).toBe(false);
    expect([...sel().ids]).toEqual([11]);
    expect(sel().focus).toBe(11);
  });

  it("只移走焦点（集合不变）也算用户改了选中", () => {
    beginFollow([10, 11]);
    batch(w(10), w(11));
    step();
    reveal.mockClear();
    useSelection.getState().set({ ids: new Set([10, 11]), focus: 11, anchor: 10 });
    step();
    expect(reveal).not.toHaveBeenCalled();
    expect(isFollowing()).toBe(false);
  });

  it("stopFollow 之后：什么也不做", () => {
    beginFollow([10]);
    stopFollow();
    batch(w(10));
    step();
    expect(sel().ids.size).toBe(0);
    expect(reveal).not.toHaveBeenCalled();
    expect(isFollowing()).toBe(false);
  });

  it("过了 FOLLOW_MS 之后的 stepFollow：不再 reveal", () => {
    beginFollow([10]);
    batch(w(10));
    step();
    vi.advanceTimersByTime(FOLLOW_MS);
    reveal.mockClear();
    step();
    expect(reveal).not.toHaveBeenCalled();
    expect(isFollowing()).toBe(false);
  });

  it("显式传入过期的 now：清掉，不 reveal", () => {
    beginFollow([10], 1000);
    batch(w(10));
    stepFollow(useCatalog.getState().entries, getImageList(), 1000 + FOLLOW_MS + 1);
    expect(reveal).not.toHaveBeenCalled();
    expect(isFollowing()).toBe(false);
  });

  it("有一个 id 永远不到：到期那一刻选中已到的并 reveal，之后不再跟随", () => {
    beginFollow([10, 11, 12]);
    batch(w(10), w(11));
    step();
    expect(reveal).not.toHaveBeenCalled();
    useGridCtx.setState({ list: getImageList() });
    vi.advanceTimersByTime(FOLLOW_MS);
    expect([...sel().ids].sort()).toEqual([10, 11]);
    expect(sel().focus).toBe(10);
    expect(reveal).toHaveBeenCalledTimes(1);
    expect(reveal).toHaveBeenCalledWith(10);
    expect(isFollowing()).toBe(false);
    reveal.mockClear();
    step();
    expect(reveal).not.toHaveBeenCalled();
  });

  it("第二次 beginFollow 覆盖第一次：旧定时器到期不产生任何动作", () => {
    beginFollow([10]);
    batch(w(10));
    useGridCtx.setState({ list: getImageList() });
    vi.advanceTimersByTime(1000);
    beginFollow([20]); // 20 还没到
    vi.advanceTimersByTime(FOLLOW_MS - 1000);
    expect(sel().ids.size).toBe(0);
    expect(reveal).not.toHaveBeenCalled();
    expect(isFollowing()).toBe(true);
  });
});

describe("stepFollow 与折叠组", () => {
  it("按目录分组、新图所在的组折叠着：展开那一组，本次不选中不 reveal；下一次再选中", () => {
    useListView.setState({ collapsed: new Set(["sub"]), collapsedFor: "dir" });
    beginFollow([10]);
    batch(w(10, "sub/10.png"));
    step();
    expect(toggle).toHaveBeenCalledTimes(1);
    expect(toggle).toHaveBeenCalledWith("sub", "dir");
    expect(useListView.getState().collapsed.has("sub")).toBe(false);
    expect(reveal).not.toHaveBeenCalled();
    step();
    expect([...sel().ids]).toEqual([10]);
    expect(reveal).toHaveBeenCalledWith(10);
    expect(toggle).toHaveBeenCalledTimes(1);
  });

  it("组本来开着：不调 toggleCollapsed", () => {
    useListView.setState({ collapsed: new Set(["other"]), collapsedFor: "dir" });
    beginFollow([10]);
    batch(w(10, "sub/10.png"));
    step();
    expect(toggle).not.toHaveBeenCalled();
    expect(reveal).toHaveBeenCalledWith(10);
  });

  it("折叠集合属于另一种分组：不当作折叠", () => {
    useListView.setState({ collapsed: new Set(["sub"]), collapsedFor: "day" });
    beginFollow([10]);
    batch(w(10, "sub/10.png"));
    step();
    expect(toggle).not.toHaveBeenCalled();
  });

  it("两个 id 落在两个折叠组：各展开一次", () => {
    useListView.setState({ collapsed: new Set(["a", "b"]), collapsedFor: "dir" });
    beginFollow([10, 11, 12]);
    batch(w(10, "a/10.png"), w(11, "b/11.png"), w(12, "a/12.png"));
    step();
    expect(toggle).toHaveBeenCalledTimes(2);
    expect(useListView.getState().collapsed.size).toBe(0);
  });

  it("用户选了按天但拍摄时间没读完：用目录键判断", () => {
    useListView.setState({ groupBy: "day", collapsed: new Set(["sub"]), collapsedFor: "dir" });
    expect(useCatalog.getState().metaReady).toBe(false);
    beginFollow([10]);
    batch(w(10, "sub/10.png"));
    step();
    expect(toggle).toHaveBeenCalledWith("sub", "dir");
  });

  it("按天分组：选中之后新图的拍摄时间到了、换进折叠着的日期组 → 展开那一组", () => {
    useListView.setState({ groupBy: "day" });
    useCatalog.getState().apply({ type: "metaProgress", generation: 1, done: 2, total: 2, finished: true });
    beginFollow([10]);
    batch(w(10));
    step();
    expect([...sel().ids]).toEqual([10]);
    const shot = 400 * DAY + 3600000;
    const key = dayKey(shot);
    useListView.setState({ collapsed: new Set([key]), collapsedFor: "day" });
    toggle.mockClear();
    reveal.mockClear();
    useCatalog.getState().apply({ type: "dims", generation: 1, items: [{ id: 10, w: 1, h: 1, shot }] });
    step();
    expect(toggle).toHaveBeenCalledTimes(1);
    expect(toggle).toHaveBeenCalledWith(key, "day");
    expect(reveal).not.toHaveBeenCalled();
    step();
    expect(reveal).toHaveBeenCalledWith(10);
  });
});

describe("stepFollow：用户接手后不再展开组", () => {
  it("已选中过 → 用户改了选中 → 新图换进折叠着的组：不调 toggleCollapsed，停止跟随", () => {
    useListView.setState({ groupBy: "day" });
    useCatalog.getState().apply({ type: "metaProgress", generation: 1, done: 2, total: 2, finished: true });
    beginFollow([10]);
    batch(w(10));
    step();
    expect([...sel().ids]).toEqual([10]);
    useSelection.getState().set({ ids: new Set([1]), focus: 1, anchor: 1 });
    const shot = 400 * DAY + 3600000;
    useListView.setState({ collapsed: new Set([dayKey(shot)]), collapsedFor: "day" });
    toggle.mockClear();
    useCatalog.getState().apply({ type: "dims", generation: 1, items: [{ id: 10, w: 1, h: 1, shot }] });
    step();
    expect(toggle).not.toHaveBeenCalled();
    expect(isFollowing()).toBe(false);
    expect(useListView.getState().collapsed.has(dayKey(shot))).toBe(true);
  });
});

describe("followInSingle", () => {
  const openSingle = (id: number) => useNav.getState().openSingle(id);
  const cur = () => {
    const s = useNav.getState().stack;
    const top = s[s.length - 1];
    return top.kind === "single" ? top.id : null;
  };

  it("id 已在单张列表里：立刻 setCurrent", () => {
    openSingle(1);
    batch(w(10));
    followInSingle(10);
    expect(cur()).toBe(10);
  });

  it("之后才到：到了再 setCurrent", () => {
    openSingle(1);
    followInSingle(10);
    expect(cur()).toBe(1);
    batch(w(10));
    expect(cur()).toBe(10);
  });

  it("3000 ms 没到：不调；之后到了也不调", () => {
    openSingle(1);
    followInSingle(10);
    vi.advanceTimersByTime(FOLLOW_MS);
    batch(w(10));
    expect(cur()).toBe(1);
  });

  it("期间视图已不是来源为 folder 的单张：不调", () => {
    openSingle(1);
    followInSingle(10);
    useNav.getState().back();
    batch(w(10));
    expect(useNav.getState().stack).toHaveLength(1);
  });

  it("来源换成对比篮：不调", () => {
    openSingle(1);
    followInSingle(10);
    useNav.getState().openSingle(2, "basket");
    batch(w(10));
    expect(cur()).toBe(2);
  });

  it("用户在等待期间换了图：不把他拉走", () => {
    openSingle(1);
    followInSingle(10);
    useNav.getState().setCurrent(2);
    batch(w(10));
    expect(cur()).toBe(2);
  });
});

describe("startPasteFollow", () => {
  it("登记到 onPasted：网格里粘贴只开始跟随；单张视图里粘贴还切到第一张新图", () => {
    const off = startPasteFollow();
    const fn = vi.mocked(onPasted).mock.lastCall![0];
    fn([10], "grid");
    expect(isFollowing()).toBe(true);
    stopFollow();
    useNav.getState().openSingle(1);
    batch(w(10), w(11));
    fn([11, 10], "single");
    expect(isFollowing()).toBe(true);
    const s = useNav.getState().stack;
    expect(s[s.length - 1]).toMatchObject({ kind: "single", id: 11 });
    off();
    const reset = vi.mocked(onPasted).mock.lastCall![0];
    expect(reset).not.toBe(fn);
  });
});
