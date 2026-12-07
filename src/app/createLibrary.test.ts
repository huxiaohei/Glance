// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../ipc/api");
vi.mock("./openFolder", () => ({ openFolder: vi.fn(async () => null) }));
vi.mock("./fileOps", async (importOriginal) => {
  const real = await importOriginal<typeof import("./fileOps")>();
  return { ...real, pickDirectory: vi.fn() };
});
vi.mock("../views/common/NamePrompt", () => ({ askName: vi.fn() }));

import { setLanguage, t } from "../i18n";
import { libraryAdd } from "../ipc/api";
import { useToast } from "../stores/toast";
import { askName } from "../views/common/NamePrompt";
import { createLibrary } from "./createLibrary";
import { pickDirectory } from "./fileOps";
import { openFolder } from "./openFolder";
import { useLibrary } from "../stores/library";

const toast = () => useToast.getState().current;

beforeEach(() => {
  setLanguage("zh-CN");
  vi.clearAllMocks();
  useToast.setState({ current: null });
  useLibrary.setState({ libraries: [] });
});

describe("createLibrary", () => {
  it("cancel_at_dialog_does_nothing", async () => {
    vi.mocked(pickDirectory).mockResolvedValue(null);
    await createLibrary();
    expect(askName).not.toHaveBeenCalled();
    expect(libraryAdd).not.toHaveBeenCalled();
  });

  it("cancel_at_name_does_nothing", async () => {
    vi.mocked(pickDirectory).mockResolvedValue("/p");
    vi.mocked(askName).mockResolvedValue(null);
    await createLibrary();
    expect(libraryAdd).not.toHaveBeenCalled();
  });

  it("success_adds_and_opens", async () => {
    vi.mocked(pickDirectory).mockResolvedValue("/p");
    vi.mocked(askName).mockResolvedValue("素材");
    vi.mocked(libraryAdd).mockResolvedValue({ id: 7, name: "素材", path: "/p/素材" } as never);
    await createLibrary();
    expect(libraryAdd).toHaveBeenCalledWith({ kind: "new", parent: "/p", name: "素材" });
    // store 里还没有这个库（事件可能晚到）也照样打开
    expect(openFolder).toHaveBeenCalledWith("/p/素材");
    expect(toast()?.text).toBe(t("library.added", { name: "素材" }));
  });

  it("exists_error_shows_toast", async () => {
    vi.mocked(pickDirectory).mockResolvedValue("/p");
    vi.mocked(askName).mockResolvedValue("素材");
    vi.mocked(libraryAdd).mockRejectedValue({ code: "exists" });
    await createLibrary();
    expect(toast()?.text).toBe(t("library.err.exists"));
    expect(openFolder).not.toHaveBeenCalled();
  });

  it("open_failure_keeps_added_toast", async () => {
    vi.mocked(pickDirectory).mockResolvedValue("/p");
    vi.mocked(askName).mockResolvedValue("素材");
    vi.mocked(libraryAdd).mockResolvedValue({ id: 7, name: "素材", path: "/p/素材" } as never);
    vi.mocked(openFolder).mockRejectedValueOnce(new Error("boom"));
    await createLibrary();
    expect(toast()?.text).toBe(t("library.added", { name: "素材" }));
  });
});
