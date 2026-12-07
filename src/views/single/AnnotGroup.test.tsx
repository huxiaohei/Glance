// @vitest-environment jsdom
import { act, fireEvent, render } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { annotNote, annotRating, annotTags, libraryAdd, tagsList } from "../../ipc/api";
import type { AnnotFull } from "../../ipc/types";
import { setLanguage, t } from "../../i18n";
import { useAnnots } from "../../stores/annots";
import { useCatalog } from "../../stores/catalog";
import { useLibrary } from "../../stores/library";
import { useSingleUi } from "../../stores/singleUi";
import AnnotGroup from "./AnnotGroup";

vi.mock("../../ipc/api");

const ok = { snapshot: 1, done: 1, notInLibrary: 0, readOnly: 0, token: 3 };
const full = (over: Partial<AnnotFull> = {}): AnnotFull => ({
  library: 9, tags: ["角色", "赛博朋克"], rating: 4, note: "冷蓝主光", source: null, ...over,
});

beforeEach(() => {
  for (const f of [annotNote, annotRating, annotTags]) {
    vi.mocked(f).mockReset();
    vi.mocked(f).mockResolvedValue(ok);
  }
  vi.mocked(tagsList).mockResolvedValue([]);
  vi.mocked(libraryAdd).mockReset();
  vi.mocked(libraryAdd).mockResolvedValue({ id: 9, name: "p", path: "/p", count: null, state: "ready", isDefault: false, thumbs: [] });
  useCatalog.getState().reset();
  useCatalog.getState().begin({ generation: 1, kind: "folder", path: "/p", name: "p", recursive: true, focus: null });
  useCatalog.getState().apply({ type: "batch", generation: 1, entries: [{ id: 1, relPath: "1.png", size: 1, mtimeMs: 1 }] });
  useLibrary.setState({ rootLibs: [{ id: 9, rel: "" }], tags: null });
  useAnnots.setState({ generation: 1, map: new Map([[1, { id: 1, tags: ["角色", "赛博朋克"], rating: 4, hasNote: true }]]) });
  useSingleUi.setState({ infoOpen: true, tagFocusPending: false });
});

const chips = (c: HTMLElement) => [...c.querySelectorAll(".annot-chip")].map((e) => e.querySelector(".annot-chip-name")!.textContent);
const stars = (c: HTMLElement) => [...c.querySelectorAll<HTMLButtonElement>(".annot-star")];
const note = (c: HTMLElement) => c.querySelector<HTMLTextAreaElement>(".annot-note")!;

describe("AnnotGroup", () => {
  it("有标注：标签胶囊、星级与备注", () => {
    const { container } = render(<AnnotGroup id={1} full={full()} />);
    expect(chips(container)).toEqual(["角色", "赛博朋克"]);
    expect(stars(container).map((s) => s.classList.contains("on"))).toEqual([true, true, true, true, false]);
    expect(note(container).value).toBe("冷蓝主光");
    expect(container.querySelector(".tag-input input")).not.toBeNull();
  });

  it("无标注：没有胶囊，星级全空，备注为空，仍有添加标签输入", () => {
    useAnnots.setState({ map: new Map() });
    const { container } = render(<AnnotGroup id={1} full={null} />);
    expect(chips(container)).toEqual([]);
    expect(stars(container).some((s) => s.classList.contains("on"))).toBe(false);
    expect(note(container).value).toBe("");
    expect(container.querySelector(".tag-input input")).not.toBeNull();
  });

  it("不在素材库：一行说明与“设为素材库”按钮", async () => {
    useLibrary.setState({ rootLibs: [] });
    const { container } = render(<AnnotGroup id={1} full={null} />);
    expect(container.textContent).toContain(t("annot.notLibrary"));
    expect(container.querySelector(".tag-input")).toBeNull();
    const btn = [...container.querySelectorAll("button")].find((b) => b.textContent === t("annot.makeLibrary"))!;
    await act(async () => void fireEvent.click(btn));
    expect(libraryAdd).toHaveBeenCalledWith({ kind: "root" });
  });

  it("搜索会话里不在素材库：只有说明，没有“设为素材库”按钮", () => {
    useCatalog.setState({ root: { generation: 2, kind: "search", path: "", name: "s", recursive: true, focus: null } });
    useLibrary.setState({ rootLibs: [] });
    const { container } = render(<AnnotGroup id={1} full={null} />);
    expect(container.textContent).toContain(t("annot.notLibrary"));
    expect([...container.querySelectorAll("button")].some((b) => b.textContent === t("annot.makeLibrary"))).toBe(false);
  });

  it("英文界面星星的说明按单复数", () => {
    setLanguage("en");
    try {
      const { container } = render(<AnnotGroup id={1} full={full()} />);
      expect(stars(container).map((s) => s.getAttribute("aria-label")).slice(0, 2)).toEqual(["1 star", "2 stars"]);
    } finally {
      setLanguage("system");
    }
  });

  it("点星星设置，点当前星级清除", async () => {
    const { container } = render(<AnnotGroup id={1} full={full()} />);
    await act(async () => void fireEvent.click(stars(container)[1]));
    expect(annotRating).toHaveBeenLastCalledWith([1], 2);
    await act(async () => void fireEvent.click(stars(container)[3]));
    expect(annotRating).toHaveBeenLastCalledWith([1], null);
  });

  it("胶囊上的 ✕ 去掉这个标签；输入回车加上", async () => {
    const { container } = render(<AnnotGroup id={1} full={full()} />);
    await act(async () => void fireEvent.click(container.querySelector(".annot-chip-x")!));
    expect(annotTags).toHaveBeenLastCalledWith([1], [], ["角色"], undefined);
    const input = container.querySelector<HTMLInputElement>(".tag-input input")!;
    act(() => void fireEvent.change(input, { target: { value: "武士" } }));
    await act(async () => void fireEvent.keyDown(input, { key: "Enter" }));
    expect(annotTags).toHaveBeenLastCalledWith([1], ["武士"], [], undefined);
  });

  it("备注失焦提交", async () => {
    const { container } = render(<AnnotGroup id={1} full={full()} />);
    act(() => void fireEvent.focus(note(container)));
    act(() => void fireEvent.change(note(container), { target: { value: "新的备注" } }));
    await act(async () => void fireEvent.blur(note(container)));
    expect(annotNote).toHaveBeenCalledWith(1, "新的备注");
  });

  it("备注没改时失焦不提交", async () => {
    const { container } = render(<AnnotGroup id={1} full={full()} />);
    act(() => void fireEvent.focus(note(container)));
    await act(async () => void fireEvent.blur(note(container)));
    expect(annotNote).not.toHaveBeenCalled();
  });

  it("备注 Esc 放弃本次修改", async () => {
    const { container } = render(<AnnotGroup id={1} full={full()} />);
    act(() => void fireEvent.focus(note(container)));
    act(() => void fireEvent.change(note(container), { target: { value: "不要了" } }));
    act(() => void fireEvent.keyDown(note(container), { key: "Escape" }));
    await act(async () => void fireEvent.blur(note(container)));
    expect(note(container).value).toBe("冷蓝主光");
    expect(annotNote).not.toHaveBeenCalled();
  });

  it("编辑中卸载（关掉面板或切图）时提交一次", async () => {
    const { container, unmount } = render(<AnnotGroup id={1} full={full()} />);
    act(() => void fireEvent.focus(note(container)));
    act(() => void fireEvent.change(note(container), { target: { value: "改了" } }));
    await act(async () => unmount());
    expect(annotNote).toHaveBeenCalledTimes(1);
    expect(annotNote).toHaveBeenCalledWith(1, "改了");
  });

  it("完整标注到达前备注只读，到达后可编辑并显示原文", () => {
    const { container, rerender } = render(<AnnotGroup id={1} full={null} />);
    expect(note(container).readOnly).toBe(true);
    rerender(<AnnotGroup id={1} full={full()} />);
    expect(note(container).readOnly).toBe(false);
    expect(note(container).value).toBe("冷蓝主光");
  });

  it("应答到达前的输入不会盖掉已有备注", async () => {
    const { container, rerender } = render(<AnnotGroup id={1} full={null} />);
    act(() => void fireEvent.focus(note(container)));
    act(() => void fireEvent.change(note(container), { target: { value: "x" } }));
    rerender(<AnnotGroup id={1} full={full()} />);
    await act(async () => void fireEvent.blur(note(container)));
    expect(annotNote).not.toHaveBeenCalled();
    expect(note(container).value).toBe("冷蓝主光");
  });

  it("编辑中外部改了备注、没改动就失焦：显示新的备注", async () => {
    const { container, rerender } = render(<AnnotGroup id={1} full={full()} />);
    act(() => void fireEvent.focus(note(container)));
    rerender(<AnnotGroup id={1} full={full({ note: "撤销回来的" })} />);
    await act(async () => void fireEvent.blur(note(container)));
    expect(note(container).value).toBe("撤销回来的");
    expect(annotNote).not.toHaveBeenCalled();
  });

  it("请求聚焦标签输入时聚焦并清掉请求", () => {
    useSingleUi.setState({ tagFocusPending: true });
    const { container } = render(<AnnotGroup id={1} full={full()} />);
    expect(document.activeElement).toBe(container.querySelector(".tag-input input"));
    expect(useSingleUi.getState().tagFocusPending).toBe(false);
  });
});
