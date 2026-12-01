import { useEffect, useState } from "react";
import { annotGet } from "../../ipc/api";
import type { AnnotFull, FileId } from "../../ipc/types";
import { libraryOf } from "../../lib/libraryScope";
import { useAnnots } from "../../stores/annots";
import { useCatalog } from "../../stores/catalog";
import { useLibrary } from "../../stores/library";

/** 这张图在不在素材库里：按它相对根目录的路径与 rootLibs 判断，条目或素材库变了会重算。 */
export function useInLibrary(id: FileId): boolean {
  const rel = useCatalog((s) => s.entries.get(id)?.relPath);
  const rootLibs = useLibrary((s) => s.rootLibs);
  return rel !== undefined && libraryOf(rel, rootLibs) !== null;
}

/**
 * 详情面板用的完整标注（备注原文与来源只在这里取，事件里不带）。enabled 为假（不在素材库）时不请求，返回 null。
 * 这张图的简要标注一变（事件到达）就重取；重取期间仍返回上一次的结果，不闪。迟到的应答只在 id 仍一致时采用。
 */
export function useAnnotFull(id: FileId, enabled: boolean): AnnotFull | null {
  const brief = useAnnots((s) => s.map.get(id));
  const [got, setGot] = useState<{ id: FileId; full: AnnotFull | null } | null>(null);
  useEffect(() => {
    if (!enabled) return;
    let live = true;
    Promise.resolve()
      .then(() => annotGet(id))
      .then((full) => {
        if (live) setGot({ id, full: full ?? null });
      })
      .catch(() => {
        if (live) setGot({ id, full: null });
      });
    return () => {
      live = false;
    };
  }, [id, brief, enabled]);
  return enabled && got?.id === id ? got.full : null;
}
