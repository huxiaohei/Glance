// @vitest-environment jsdom
import { act, fireEvent, render } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { annotTags, fsUndo, tagsList } from "../../ipc/api";
import { undoLast } from "../../app/fileOps";
import { useAnnots } from "../../stores/annots";
import { useCatalog } from "../../stores/catalog";
import { useLibrary } from "../../stores/library";
import { useNav } from "../../stores/nav";
import { useTagEditor } from "../../stores/tagEditor";
import { t } from "../../i18n";
import TagEditorHost from "./TagEditorHost";

vi.mock("../../ipc/api");

const flush = () => act(async () => void (await new Promise((r) => setTimeout(r, 0))));

beforeEach(() => {
  vi.mocked(annotTags).mockReset();
  vi.mocked(annotTags).mockResolvedValue({ snapshot: 1, done: 2, notInLibrary: 0, readOnly: 0, token: 7 });
  vi.mocked(tagsList).mockResolvedValue([{ name: "场景", count: 3, depth: 0 }]);
  vi.mocked(fsUndo).mockReset();
  vi.mocked(fsUndo).mockResolvedValue({ kind: "annotate", failed: [] } as never);
  useCatalog.getState().reset();
  useNav.getState().reset();
  useCatalog.getState().begin({ generation: 1, kind: "folder", path: "/p", name: "p", recursive: true, focus: null });
  useCatalog.getState().apply({
    type: "batch",
    generation: 1,
    entries: [1, 2, 3].map((id) => ({ id, relPath: id === 3 ? `out/${id}.png` : `lib/${id}.png`, size: 1, mtimeMs: 1 })),
  });
  useLibrary.setState({ rootLibs: [{ id: 9, rel: "lib" }], tags: null });
  useAnnots.setState({
    generation: 1,
    map: new Map([
      [1, { id: 1, tags: ["角色", "场景"] }],
      [2, { id: 2, tags: ["角色"] }],
    ]),
  });
  useTagEditor.getState().close();
});

function open(ids: number[]) {
  const view = render(<TagEditorHost />);
  act(() => useTagEditor.getState().show(ids, { x: 10, y: 10 }));
  return view.container;
}
const input = (c: HTMLElement) => c.querySelector<HTMLInputElement>(".tag-input input")!;
const row = (c: HTMLElement, name: string) =>
  [...c.querySelectorAll<HTMLButtonElement>(".tag-editor-row")].find((b) => b.textContent!.includes(name))!;

describe("TagEditor", () => {
  it("列出已有标签的勾选状态：全部有为 all，部分有为 some", () => {
    const c = open([1, 2]);
    expect(row(c, "角色").dataset.state).toBe("all");
    expect(row(c, "场景").dataset.state).toBe("some");
  });

  it("回车新建并调用 annotTags；第二次改动带 extend", async () => {
    const c = open([1, 2]);
    act(() => void fireEvent.change(input(c), { target: { value: "新标签" } }));
    act(() => void fireEvent.keyDown(input(c), { key: "Enter" }));
    await flush();
    expect(annotTags).toHaveBeenNthCalledWith(1, [1, 2], ["新标签"], [], undefined);
    act(() => void fireEvent.click(row(c, "场景")));
    await flush();
    expect(annotTags).toHaveBeenNthCalledWith(2, [1, 2], ["场景"], [], 7);
  });

  it("关掉后迟到的应答不写进新打开的弹层", async () => {
    let resolve!: (v: Awaited<ReturnType<typeof annotTags>>) => void;
    vi.mocked(annotTags).mockReturnValueOnce(new Promise((r) => (resolve = r)));
    const c = open([1, 2]);
    act(() => void fireEvent.click(row(c, "场景")));
    act(() => useTagEditor.getState().close());
    act(() => useTagEditor.getState().show([2], { x: 5, y: 5 }));
    await act(async () => resolve({ snapshot: 1, done: 2, notInLibrary: 0, readOnly: 0, token: 7 }));
    await flush();
    expect(useTagEditor.getState().open).toEqual({ ids: [2], anchor: { x: 5, y: 5 } });
  });

  it("all 点一下从全部去掉", async () => {
    const c = open([1, 2]);
    act(() => void fireEvent.click(row(c, "角色")));
    await flush();
    expect(annotTags).toHaveBeenCalledWith([1, 2], [], ["角色"], undefined);
  });

  it("不在素材库里的图不发给后端，底部说明张数", async () => {
    const c = open([1, 3]);
    expect(c.textContent).toContain(t("annot.notInLibraryTag", { n: 1 }));
    act(() => void fireEvent.change(input(c), { target: { value: "x" } }));
    act(() => void fireEvent.keyDown(input(c), { key: "Enter" }));
    await flush();
    expect(annotTags).toHaveBeenCalledWith([1], ["x"], [], undefined);
  });

  it("Esc 与点外面关闭", () => {
    const c = open([1, 2]);
    act(() => void fireEvent.keyDown(input(c), { key: "Escape" }));
    expect(useTagEditor.getState().open).toBeNull();
    act(() => useTagEditor.getState().show([1], { x: 0, y: 0 }));
    expect(c.querySelector(".tag-editor")).not.toBeNull();
    act(() => void fireEvent.pointerDown(document.body));
    expect(useTagEditor.getState().open).toBeNull();
  });

  it("tag_editor_changes_survive_close_and_undo_once", async () => {
    const c = open([1, 2]);
    act(() => void fireEvent.change(input(c), { target: { value: "甲" } }));
    act(() => void fireEvent.keyDown(input(c), { key: "Enter" }));
    act(() => void fireEvent.change(input(c), { target: { value: "乙" } }));
    act(() => void fireEvent.keyDown(input(c), { key: "Enter" }));
    act(() => void fireEvent.change(input(c), { target: { value: "丙" } }));
    act(() => void fireEvent.keyDown(input(c), { key: "Enter" }));
    // 改动还没全部应答时就关掉
    act(() => useTagEditor.getState().close());
    await flush();
    await flush();
    const calls = vi.mocked(annotTags).mock.calls;
    expect(calls.map((x) => x[1])).toEqual([["甲"], ["乙"], ["丙"]]);
    expect(calls[0][3]).toBeUndefined();
    expect(calls[1][3]).toBe(7);
    expect(calls[2][3]).toBe(calls[1][3]);
    await act(async () => void (await undoLast()));
    expect(fsUndo).toHaveBeenCalledTimes(1);
  });
});
