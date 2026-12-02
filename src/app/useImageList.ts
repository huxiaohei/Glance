import { deriveList, type ImageList, type ListGroupBy, type ListOptions, type ListSortKey } from "../lib/deriveList";
import { effectiveListing } from "../lib/effectiveListing";
import { useCatalog } from "../stores/catalog";
import { useListView } from "../stores/listView";
import { useSearch } from "../stores/search";

/** ready：查重分组时组内按像素排，尺寸（dims 事件）不改 listVersion，读完那一刻要重算一次。 */
interface Key extends ListOptions { listVersion: number; ready: boolean }
const NO_COLLAPSED: ReadonlySet<string> = new Set();
let cached: { key: Key; list: ImageList } | null = null;

const sameKey = (a: Key, b: Key) =>
  a.listVersion === b.listVersion && a.sort === b.sort && a.groupBy === b.groupBy && a.includeSubdirs === b.includeSubdirs &&
  a.dirFilter === b.dirFilter && a.ready === b.ready && a.collapsed === b.collapsed && a.filter === b.filter && a.score === b.score;

/** 网格与面板实际使用的排序与分组：拍摄时间读完之前沿用原排序（见 effectiveListing）。 */
export function getEffectiveListing(): { sort: ListSortKey; groupBy: ListGroupBy } {
  const { sort, groupBy, fallbackSort } = useListView.getState();
  return effectiveListing({ sort, groupBy, fallbackSort, metaReady: useCatalog.getState().metaReady });
}

/** 当前目录按生效的排序、分组、筛选、折叠派生出的有序列表。模块级缓存：catalog.listVersion 与各选项不变时
 *  返回同一个对象，网格、单张视图与命令共用一份。尺寸补全与读取期间的拍摄时间不改变 listVersion，不触发重算；
 *  缓存键用生效值，所以拍摄时间读完那一刻只在生效值真的变了时才换对象。 */
export function getImageList(): ImageList {
  const { entries, listVersion } = useCatalog.getState();
  const { includeSubdirs, dirFilter, collapsed, collapsedFor } = useListView.getState();
  const { sort, groupBy } = getEffectiveListing();
  // 原地过滤：结果对象每次换新（setInPlace），按引用比较即可
  const { mode, inPlace } = useSearch.getState();
  const filter = mode === "inPlace" && inPlace ? inPlace.ids : undefined;
  const score = mode === "inPlace" && inPlace ? inPlace.score : undefined;
  // 折叠集合属于另一种分组时不生效（组键对不上）
  const key: Key = {
    listVersion, sort, includeSubdirs, dirFilter, groupBy, filter, score,
    ready: groupBy === "dup" ? useCatalog.getState().metaReady : true,
    collapsed: collapsedFor === groupBy ? collapsed : NO_COLLAPSED,
  };
  if (!cached || !sameKey(cached.key, key)) {
    cached = { key, list: deriveList(entries.values(), key) };
  }
  return cached.list;
}

/** 组件里使用：订阅派生所需的输入，返回共享的 getImageList() 结果。 */
export function useImageList(): ImageList {
  useCatalog((s) => s.listVersion);
  useCatalog((s) => s.metaReady);
  useListView((s) => s.sort);
  useListView((s) => s.groupBy);
  useListView((s) => s.fallbackSort);
  useListView((s) => s.includeSubdirs);
  useListView((s) => s.dirFilter);
  useListView((s) => s.collapsed);
  useListView((s) => s.collapsedFor);
  useSearch((s) => s.mode);
  useSearch((s) => s.inPlace);
  return getImageList();
}
