// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ACTION_MS, showToast } from "./toast";

let root: ShadowRoot;
beforeEach(() => {
  vi.useFakeTimers();
  root = document.createElement("div").attachShadow({ mode: "open" });
});
afterEach(() => vi.useRealTimers());

describe("showToast", () => {
  it("removes itself after 2000 ms", () => {
    showToast(root, "Saved", "a.png");
    expect(root.querySelectorAll(".toast")).toHaveLength(1);
    vi.advanceTimersByTime(1999);
    expect(root.querySelectorAll(".toast")).toHaveLength(1);
    vi.advanceTimersByTime(1);
    expect(root.querySelectorAll(".toast")).toHaveLength(0);
  });

  it("a new toast replaces the old one and restarts the timer", () => {
    showToast(root, "one");
    vi.advanceTimersByTime(1500);
    showToast(root, "two", undefined, "error");
    expect(root.querySelectorAll(".toast")).toHaveLength(1);
    expect(root.querySelector(".toast")!.textContent).toContain("two");
    expect(root.querySelector(".toast.error")).not.toBeNull();
    vi.advanceTimersByTime(1500);
    expect(root.querySelectorAll(".toast")).toHaveLength(1);
    vi.advanceTimersByTime(500);
    expect(root.querySelectorAll(".toast")).toHaveLength(0);
  });

  it("a progress toast stays past 2 s, is replaced by the next, and is capped at 120 s", () => {
    showToast(root, "1 / 3", undefined, "progress");
    vi.advanceTimersByTime(60000);
    expect(root.querySelectorAll(".toast")).toHaveLength(1);
    showToast(root, "2 / 3", undefined, "progress");
    expect(root.querySelectorAll(".toast")).toHaveLength(1);
    vi.advanceTimersByTime(119999);
    expect(root.querySelectorAll(".toast")).toHaveLength(1);
    vi.advanceTimersByTime(1);
    expect(root.querySelectorAll(".toast")).toHaveLength(0);
  });

  it("action toast stays 6s and runs once", () => {
    const run = vi.fn();
    showToast(root, "Saved", undefined, "ok", { action: { label: "Show", run } });
    const btn = root.querySelector("button") as HTMLButtonElement;
    expect(btn.textContent).toBe("Show");
    vi.advanceTimersByTime(ACTION_MS - 100);
    expect(root.querySelectorAll(".toast")).toHaveLength(1);
    btn.click();
    btn.click();
    expect(run).toHaveBeenCalledTimes(1);
    expect(btn.disabled).toBe(true);
    vi.advanceTimersByTime(200);
    expect(root.querySelectorAll(".toast")).toHaveLength(0);
  });

  it("thumb hidden on error", () => {
    showToast(root, "Saved", undefined, "ok", { thumb: "https://x/a.png" });
    const img = root.querySelector("img") as HTMLImageElement;
    expect(img.getAttribute("src")).toBe("https://x/a.png");
    expect(img.hidden).toBe(false);
    img.dispatchEvent(new Event("error"));
    expect(img.hidden).toBe(true);
    expect(root.querySelector(".toast")!.classList.contains("has-thumb")).toBe(false);
  });
});
