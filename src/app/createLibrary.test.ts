// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../ipc/api");
vi.mock("./openFolder", () => ({ openFolder: vi.fn(async () => null) }));
vi.mock("./fileOps", async (importOriginal) => {
  const real = await importOriginal<typeof import("./fileOps")>();
  return { ...real, pickDirectory: vi.fn() };
});
vi.mock("../views/common/NamePrompt", () => ({ askName: vi.fn() }));
vi.mock("./libraryActions", async (importOriginal) => {
  const real = await importOriginal<typeof import("./libraryActions")>();
  return { ...real, openLibrary: vi.fn(async () => {}) };
});

import { setLanguage, t } from "../i18n";
import { libraryAdd } from "../ipc/api";
import { useToast } from "../stores/toast";
import { askName } from "../views/common/NamePrompt";
import { createLibrary } from "./createLibrary";
import { pickDirectory } from "./fileOps";
import { openLibrary } from "./libraryActions";

const toast = () => useToast.getState().current;

beforeEach(() => {
  setLanguage("zh-CN");
  vi.clearAllMocks();
  useToast.setState({ current: null });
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
    vi.mocked(libraryAdd).mockResolvedValue({ id: 7, name: "素材" } as never);
    await createLibrary();
    expect(libraryAdd).toHaveBeenCalledWith({ kind: "new", parent: "/p", name: "素材" });
    expect(openLibrary).toHaveBeenCalledWith(7);
    expect(toast()?.text).toBe(t("library.added", { name: "素材" }));
  });

  it("exists_error_shows_toast", async () => {
    vi.mocked(pickDirectory).mockResolvedValue("/p");
    vi.mocked(askName).mockResolvedValue("素材");
    vi.mocked(libraryAdd).mockRejectedValue({ code: "exists" });
    await createLibrary();
    expect(toast()?.text).toBe(t("library.err.exists"));
    expect(openLibrary).not.toHaveBeenCalled();
  });
});
