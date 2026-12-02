// @vitest-environment jsdom
import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import { t } from "../../i18n";
import { emptyQuery } from "../../lib/searchQuery";
import { useSearch } from "../../stores/search";
import NoResults from "./NoResults";

describe("NoResults", () => {
  beforeEach(() => useSearch.getState().reset());

  it("显示“没有找到”与条件胶囊，点 ✕ 去掉该条件", () => {
    useSearch.getState().setQuery({ ...emptyQuery({ kind: "folder" }), text: "cat", formats: ["png"], orient: { shape: "landscape" } });
    render(<NoResults />);
    expect(screen.getByText(t("search.status.none"))).toBeTruthy();
    const xs = screen.getAllByRole("button", { name: t("filter.remove") });
    expect(xs.length).toBe(2);
    fireEvent.click(xs[0]);
    expect(useSearch.getState().query.formats).toBeUndefined();
    expect(useSearch.getState().query.orient).toEqual({ shape: "landscape" });
  });

  it("有 pending 时写明没建完，没有则不写", () => {
    useSearch.getState().setMode("session");
    useSearch.getState().setSession({ pending: 5, offline: 0 }, 1);
    const { rerender } = render(<NoResults />);
    expect(screen.getByText(t("search.status.pending", { n: 5 }))).toBeTruthy();
    useSearch.getState().setSession({ pending: 0, offline: 0 }, 1);
    rerender(<NoResults />);
    expect(screen.queryByText(t("search.status.pending", { n: 5 }))).toBeNull();
  });
});
