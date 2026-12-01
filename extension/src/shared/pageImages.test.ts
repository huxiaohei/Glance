// @vitest-environment jsdom
import { beforeEach, describe, expect, it } from "vitest";
import { findCandidates } from "./pageImages";

const img = (src: string, w: number, h: number) => {
  const i = document.createElement("img");
  i.setAttribute("src", src);
  Object.defineProperty(i, "naturalWidth", { value: w });
  Object.defineProperty(i, "naturalHeight", { value: h });
  document.body.append(i);
  return i;
};

beforeEach(() => (document.body.innerHTML = ""));

describe("findCandidates", () => {
  it("counts a repeated url once", () => {
    img("https://a/x.png", 400, 300);
    img("https://a/x.png", 400, 300);
    expect(findCandidates(document).items).toEqual([{ src: "https://a/x.png", w: 400, h: 300 }]);
  });

  it("skips images whose long edge is under 120 and counts them", () => {
    img("https://a/s.png", 60, 60);
    img("https://a/b.png", 600, 100);
    const r = findCandidates(document);
    expect(r.skipped).toBe(1);
    expect(r.items.map((i) => i.src)).toEqual(["https://a/b.png"]);
  });

  it("keeps images of unknown size without counting them skipped", () => {
    img("https://a/u.png", 0, 0);
    expect(findCandidates(document)).toMatchObject({ items: [{ src: "https://a/u.png" }], skipped: 0 });
  });

  it("collects all background-image urls and ignores gradients", () => {
    const d = document.createElement("div");
    d.style.backgroundImage = 'linear-gradient(red, blue), url("https://a/bg1.jpg"), url(https://a/bg2.jpg)';
    document.body.append(d);
    const srcs = findCandidates(document).items.map((i) => i.src);
    expect(srcs).toEqual(["https://a/bg1.jpg", "https://a/bg2.jpg"]);
  });

  it("resolves relative urls and drops other schemes", () => {
    img("/rel.png", 300, 300);
    img("ftp://a/x.png", 300, 300);
    img("data:image/png;base64,AAAA", 300, 300);
    const srcs = findCandidates(document).items.map((i) => i.src);
    expect(srcs).toEqual([new URL("/rel.png", document.baseURI).href, "data:image/png;base64,AAAA"]);
  });

  it("returns at most 500", () => {
    for (let i = 0; i < 600; i++) img(`https://a/${i}.png`, 400, 400);
    expect(findCandidates(document).items).toHaveLength(500);
  });
});
