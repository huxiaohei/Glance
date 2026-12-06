import { describe, expect, it } from "vitest";
import { compareHints, editHints, gridHints, singleHints } from "./keyHints";

describe("gridHints", () => {
  it("没有选中、篮空：没有提示", () => {
    expect(gridHints({ selected: 0, selectedNotInBasket: 0, basket: 0 })).toEqual([]);
  });

  it("没有选中、篮里有图：只提示进入对比", () => {
    expect(gridHints({ selected: 0, selectedNotInBasket: 0, basket: 3 })).toEqual([{ id: "compare.open", n: 3 }]);
  });

  it("选中一张且不在篮里、篮空：加入对比与放大查看", () => {
    expect(gridHints({ selected: 1, selectedNotInBasket: 1, basket: 0 })).toEqual([
      { id: "basket.add", n: 1 },
      { id: "grid.open" },
    ]);
  });

  it("选中多张、部分不在篮里、篮里有图：加入未在篮里的张数，再进入对比，不提示放大查看", () => {
    expect(gridHints({ selected: 4, selectedNotInBasket: 2, basket: 5 })).toEqual([
      { id: "basket.add", n: 2 },
      { id: "compare.open", n: 5 },
    ]);
  });

  it("选中一张、不在篮里、篮里有图：三条，按可能性排序", () => {
    expect(gridHints({ selected: 1, selectedNotInBasket: 1, basket: 2 })).toEqual([
      { id: "basket.add", n: 1 },
      { id: "compare.open", n: 2 },
      { id: "grid.open" },
    ]);
  });

  it("选中的全在篮里：移出对比（选中张数）、进入对比、单张时放大查看", () => {
    expect(gridHints({ selected: 1, selectedNotInBasket: 0, basket: 3 })).toEqual([
      { id: "basket.remove", n: 1 },
      { id: "compare.open", n: 3 },
      { id: "grid.open" },
    ]);
    expect(gridHints({ selected: 2, selectedNotInBasket: 0, basket: 3 })).toEqual([
      { id: "basket.remove", n: 2 },
      { id: "compare.open", n: 3 },
    ]);
  });

  it("最多三条", () => {
    for (const s of [0, 1, 2, 5])
      for (const nb of [0, 1, s])
        for (const b of [0, 1, 9]) expect(gridHints({ selected: s, selectedNotInBasket: Math.min(nb, s), basket: b }).length).toBeLessThanOrEqual(3);
  });
});

describe("singleHints", () => {
  it("当前不在篮里、篮空：加入对比与切换", () => {
    expect(singleHints({ currentInBasket: false, basket: 0 })).toEqual([{ id: "basket.add" }, { id: "single.switch" }]);
  });

  it("当前在篮里：移出对比、进入对比（篮内张数）、切换", () => {
    expect(singleHints({ currentInBasket: true, basket: 2 })).toEqual([
      { id: "basket.remove" },
      { id: "compare.open", n: 2 },
      { id: "single.switch" },
    ]);
  });

  it("当前不在篮里、篮里有图：加入对比、进入对比、切换", () => {
    expect(singleHints({ currentInBasket: false, basket: 4 })).toEqual([
      { id: "basket.add" },
      { id: "compare.open", n: 4 },
      { id: "single.switch" },
    ]);
  });
});

describe("compareHints", () => {
  it("未放大、面板未开：同步缩放、同步开关、添加面板", () => {
    expect(compareHints({ zoomed: false })).toEqual([
      { id: "compare.zoom" },
      { id: "compare.sync" },
      { id: "compare.panel" },
    ]);
  });

  it("面板已开（焦点在墙）：同步缩放、同步开关、移出", () => {
    expect(compareHints({ zoomed: false, panelOpen: true })).toEqual([
      { id: "compare.zoom" },
      { id: "compare.sync" },
      { id: "compare.remove" },
    ]);
  });

  it("焦点在面板里：只提示面板的键", () => {
    expect(compareHints({ zoomed: true, panelOpen: true, panelFocus: true })).toEqual([
      { id: "panel.move" },
      { id: "panel.toggle" },
      { id: "panel.back" },
    ]);
  });

  it("已放大：同步缩放、平移、同步开关（截到三条，去掉移出）", () => {
    expect(compareHints({ zoomed: true })).toEqual([{ id: "compare.zoom" }, { id: "compare.pan" }, { id: "compare.sync" }]);
  });

describe("compareHints 同步关", () => {
  it("同步关时缩放提示标为 solo，其余不变", () => {
    expect(compareHints({ zoomed: false, sync: false })).toEqual([
      { id: "compare.zoom", solo: true },
      { id: "compare.sync" },
      { id: "compare.panel" },
    ]);
  });
});
});

describe("editHints", () => {
  it("hints_in_edit_mode：编辑中只提示保存与取消", () => {
    expect(editHints()).toEqual([{ id: "edit.save" }, { id: "edit.cancel" }]);
  });

  it("batch_mode_enter_is_process：批量模式下回车是开始处理", () => {
    expect(editHints({ batch: true })).toEqual([{ id: "edit.batchRun" }, { id: "edit.cancel" }]);
    expect(editHints({ batch: false })).toEqual([{ id: "edit.save" }, { id: "edit.cancel" }]);
  });

  it("hold_original_hint：能看原图时最后提示按住看原图", () => {
    expect(editHints({ original: true })).toEqual([{ id: "edit.save" }, { id: "edit.cancel" }, { id: "edit.original" }]);
    expect(editHints({ batch: true, original: true })).toEqual([
      { id: "edit.batchRun" }, { id: "edit.cancel" }, { id: "edit.original" },
    ]);
  });
});

describe("加标签提示", () => {
  it("选中图在素材库里时网格提示含 annot.tag，紧跟在对比篮那条后面", () => {
    expect(gridHints({ selected: 1, selectedNotInBasket: 1, basket: 0, selectedInLibrary: true })).toEqual([
      { id: "basket.add", n: 1 },
      { id: "annot.tag" },
      { id: "grid.open" },
    ]);
    expect(gridHints({ selected: 1, selectedNotInBasket: 1, basket: 0, selectedInLibrary: false }).map((h) => h.id)).not.toContain("annot.tag");
    expect(gridHints({ selected: 0, selectedNotInBasket: 0, basket: 0, selectedInLibrary: true })).toEqual([]);
  });

  it("单张视图当前图在素材库里时也提示", () => {
    expect(singleHints({ currentInBasket: false, basket: 0, inLibrary: true })).toEqual([
      { id: "basket.add" },
      { id: "annot.tag" },
      { id: "single.switch" },
    ]);
  });
});

describe("搜索提示", () => {
  it("没有选中、搜索进行中：先提示清除搜索", () => {
    expect(gridHints({ selected: 0, selectedNotInBasket: 0, basket: 0, searching: true })).toEqual([{ id: "search.clear" }]);
  });

  it("没有选中、没搜索：提示搜索", () => {
    expect(gridHints({ selected: 0, selectedNotInBasket: 0, basket: 0, canSearch: true })).toEqual([{ id: "search.focus" }]);
  });

  it("选中一张：提示查找相似，排在最前三条之内", () => {
    const hints = gridHints({ selected: 1, selectedNotInBasket: 1, basket: 2, canSearch: true });
    expect(hints).toHaveLength(3);
    expect(hints.map((h) => h.id)).toContain("search.similar");
  });

  it("不传搜索字段时与原来一致", () => {
    expect(gridHints({ selected: 0, selectedNotInBasket: 0, basket: 0 })).toEqual([]);
  });
});
