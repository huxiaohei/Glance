import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { annotRating, fsUndoToken } from "../ipc/api";
import { setLanguage, t } from "../i18n";
import { useCatalog } from "../stores/catalog";
import { useLibrary } from "../stores/library";
import { useNav } from "../stores/nav";
import { useSelection } from "../stores/selection";
import { useSingleUi } from "../stores/singleUi";
import { useTagEditor } from "../stores/tagEditor";
import { useToast } from "../stores/toast";
import { allCommands } from "./commands";
import { registerAnnotCommands } from "./annotCommands";

vi.mock("../ipc/api");

const run = (id: string) => {
  const cmd = allCommands().find((c) => c.id === id);
  if (!cmd) throw new Error(`no command ${id}`);
  cmd.run({ shift: false, repeat: false });
};
const flush = () => new Promise((r) => setTimeout(r, 0));

let off = () => {};
beforeEach(() => {
  vi.mocked(annotRating).mockReset();
  vi.mocked(annotRating).mockResolvedValue({ snapshot: 1, done: 2, notInLibrary: 0, readOnly: 0, token: 5 });
  useCatalog.getState().reset();
  useNav.getState().reset();
  useSelection.getState().clear();
  useToast.setState({ current: null });
  useTagEditor.getState().close();
  useSingleUi.setState({ infoOpen: false });
  useCatalog.getState().begin({ generation: 1, kind: "folder", path: "/p", name: "p", recursive: true, focus: null });
  useCatalog.getState().apply({
    type: "batch",
    generation: 1,
    entries: [1, 2, 3].map((id) => ({ id, relPath: `${id}.png`, size: 1, mtimeMs: 1 })),
  });
  useLibrary.setState({ rootLibs: [{ id: 9, rel: "" }] });
  off = registerAnnotCommands();
});
afterEach(() => off());

describe("annotCommands", () => {
  it("登记的键与视图", () => {
    const mine = allCommands().filter((c) => c.id.startsWith("annot."));
    expect(mine.map((c) => [c.id, c.keys[0]])).toEqual([
      ["annot.tag", "T"],
      ["annot.rate1", "Mod+1"],
      ["annot.rate2", "Mod+2"],
      ["annot.rate3", "Mod+3"],
      ["annot.rate4", "Mod+4"],
      ["annot.rate5", "Mod+5"],
      ["annot.rateClear", "Mod+0"],
    ]);
    for (const c of mine) {
      expect(c.views).toEqual(["grid", "single"]);
      expect(c.allowInInput).toBeFalsy();
    }
  });

  it("网格没有选中时 Mod+3 不做事", async () => {
    run("annot.rate3");
    await flush();
    expect(annotRating).not.toHaveBeenCalled();
  });

  it("有选中时 Mod+3 对选中的图设 3 星，提示带撤销", async () => {
    useSelection.setState({ ids: new Set([3, 1]), focus: 1, anchor: 1 });
    run("annot.rate3");
    await flush();
    expect(annotRating).toHaveBeenCalledWith([1, 3], 3);
    const toast = useToast.getState().current!;
    expect(toast.text).toBe(t("annot.rated", { n: 3 }));
    expect(toast.actions?.[0].label).toBe(t("fs.undo"));
    vi.mocked(fsUndoToken).mockResolvedValue({ kind: "annotate", done: 2, failed: [], superseded: false });
    toast.actions![0].run();
    await flush();
    expect(fsUndoToken).toHaveBeenCalledWith(5);
  });

  it("英文界面 1 星用单数", async () => {
    setLanguage("en");
    try {
      useSelection.setState({ ids: new Set([1]), focus: 1, anchor: 1 });
      run("annot.rate1");
      await flush();
      expect(useToast.getState().current!.text).toBe("Rated 1 star");
      useSelection.setState({ ids: new Set([1]), focus: 1, anchor: 1 });
      run("annot.rate3");
      await flush();
      expect(useToast.getState().current!.text).toBe("Rated 3 stars");
    } finally {
      setLanguage("system");
    }
  });

  it("Mod+0 传 null，提示已清除星级", async () => {
    useSelection.setState({ ids: new Set([2]), focus: 2, anchor: 2 });
    run("annot.rateClear");
    await flush();
    expect(annotRating).toHaveBeenCalledWith([2], null);
    expect(useToast.getState().current!.text).toBe(t("annot.ratingCleared"));
  });

  it("全部不在素材库：后端计数为全部时提示这个文件夹不是素材库，带“设为素材库”", async () => {
    vi.mocked(annotRating).mockResolvedValue({ snapshot: null, done: 0, notInLibrary: 1, readOnly: 0, token: null });
    useSelection.setState({ ids: new Set([2]), focus: 2, anchor: 2 });
    run("annot.rate1");
    await flush();
    const toast = useToast.getState().current!;
    expect(toast.text).toBe(t("annot.notLibrary"));
    expect(toast.actions?.[0].label).toBe(t("annot.makeLibrary"));
  });

  it("搜索会话里全部不在素材库：提示不带“设为素材库”", async () => {
    useCatalog.setState({ root: { generation: 2, kind: "search", path: "", name: "s", recursive: true, focus: null } });
    vi.mocked(annotRating).mockResolvedValue({ snapshot: null, done: 0, notInLibrary: 1, readOnly: 0, token: null });
    useSelection.setState({ ids: new Set([2]), focus: 2, anchor: 2 });
    run("annot.rate1");
    await flush();
    const toast = useToast.getState().current!;
    expect(toast.text).toBe(t("annot.notLibrary"));
    expect(toast.actions ?? []).toHaveLength(0);
  });

  it("部分不在素材库：提示 N 张未改", async () => {
    vi.mocked(annotRating).mockResolvedValue({ snapshot: 1, done: 1, notInLibrary: 1, readOnly: 0, token: 5 });
    useSelection.setState({ ids: new Set([1, 2]), focus: 1, anchor: 1 });
    run("annot.rate2");
    await flush();
    expect(useToast.getState().current!.text).toContain(t("annot.notInLibrarySome", { n: 1 }));
  });

  it("不在素材库时 T 出提示而不开弹层", () => {
    useLibrary.setState({ rootLibs: [] });
    useSelection.setState({ ids: new Set([1]), focus: 1, anchor: 1 });
    run("annot.tag");
    expect(useTagEditor.getState().open).toBeNull();
    expect(useToast.getState().current!.text).toBe(t("annot.notLibrary"));
  });

  it("网格里有选中时 T 打开弹层，对象是选中的图", () => {
    useSelection.setState({ ids: new Set([2, 1]), focus: 2, anchor: 2 });
    run("annot.tag");
    expect(useTagEditor.getState().open?.ids).toEqual([1, 2]);
  });

  it("网格里没有选中时 T 不做事", () => {
    run("annot.tag");
    expect(useTagEditor.getState().open).toBeNull();
    expect(useToast.getState().current).toBeNull();
  });

  it("单张视图里 T：打开详情面板并请求聚焦标签输入，不开弹层", () => {
    useNav.getState().openSingle(2);
    run("annot.tag");
    expect(useTagEditor.getState().open).toBeNull();
    expect(useSingleUi.getState().infoOpen).toBe(true);
    expect(useSingleUi.getState().tagFocusPending).toBe(true);
  });
});
