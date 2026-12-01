// 找出页面上的图片候选：<img>（含 <picture> 里选中的那张）与 CSS 背景图。
export interface Candidate {
  src: string;
  w: number;
  h: number;
}

export const MAX_CANDIDATES = 500;
export const MIN_EDGE = 120;

const URL_RE = /url\(\s*(?:"([^"]*)"|'([^']*)'|([^)'"\s]*))\s*\)/g;

/** 只收 http(s)、data、blob；相对网址按文档的 baseURI 解析。 */
function normalize(raw: string, base: string): string | null {
  if (!raw) return null;
  try {
    const u = new URL(raw, base);
    return /^(https?|data|blob):$/.test(u.protocol) ? u.href : null;
  } catch {
    return null;
  }
}

/**
 * 尺寸未知（w、h 为 0：图片还没加载完，或背景图）的不算“小图”，照收并留给用户判断；
 * 只有已知长边 < 120 px 的才计入 `skipped`。
 */
export function findCandidates(doc: Document): { items: Candidate[]; skipped: number } {
  const seen = new Set<string>();
  const items: Candidate[] = [];
  let skipped = 0;
  const base = doc.baseURI;
  const view = doc.defaultView;

  const add = (raw: string, w: number, h: number) => {
    if (items.length >= MAX_CANDIDATES) return;
    const src = normalize(raw, base);
    if (!src || seen.has(src)) return;
    seen.add(src);
    if (w > 0 && h > 0 && Math.max(w, h) < MIN_EDGE) {
      skipped++;
      return;
    }
    items.push({ src, w, h });
  };

  for (const img of Array.from(doc.querySelectorAll("img"))) {
    if (items.length >= MAX_CANDIDATES) break;
    add(img.currentSrc || img.src, img.naturalWidth || 0, img.naturalHeight || 0);
  }
  if (view) {
    for (const el of Array.from(doc.querySelectorAll("*"))) {
      if (items.length >= MAX_CANDIDATES) break;
      let bg = "";
      try {
        bg = view.getComputedStyle(el).backgroundImage;
      } catch {
        continue;
      }
      if (!bg || bg === "none") continue;
      for (const m of bg.matchAll(URL_RE)) add(m[1] ?? m[2] ?? m[3] ?? "", 0, 0);
    }
  }
  return { items, skipped };
}
