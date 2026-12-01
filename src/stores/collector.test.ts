import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../ipc/api");

import { inboxUnread, libraryOpenInbox } from "../ipc/api";
import { useCollector } from "./collector";

beforeEach(() => {
  vi.clearAllMocks();
  useCollector.setState({ inbox: 0, status: null });
});

describe("useCollector 收集箱计数", () => {
  it("inbox 事件更新计数", () => {
    useCollector.getState().apply({ type: "inbox", count: 4 });
    expect(useCollector.getState().inbox).toBe(4);
  });

  it("启动时取一次初始计数", async () => {
    vi.mocked(inboxUnread).mockResolvedValue(2);
    await useCollector.getState().loadInbox();
    expect(useCollector.getState().inbox).toBe(2);
  });

  it("openInbox 后为 0；没有默认库（返回 false）时不动", async () => {
    useCollector.setState({ inbox: 5 });
    vi.mocked(libraryOpenInbox).mockResolvedValue(true);
    await useCollector.getState().openInbox();
    expect(useCollector.getState().inbox).toBe(0);
    useCollector.setState({ inbox: 5 });
    vi.mocked(libraryOpenInbox).mockResolvedValue(false);
    await useCollector.getState().openInbox();
    expect(useCollector.getState().inbox).toBe(5);
  });
});
