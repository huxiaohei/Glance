import { useEffect } from "react";
import { useCatalog } from "../../stores/catalog";
import { useNav } from "../../stores/nav";
import { useTagEditor } from "../../stores/tagEditor";
import TagEditor from "./TagEditor";

const close = () => useTagEditor.getState().close();

/** 挂在 App 上：有打开请求时显示加标签弹层；换目录或换视图时关掉。 */
export default function TagEditorHost() {
  const open = useTagEditor((s) => s.open);
  const root = useCatalog((s) => s.root);
  const top = useNav((s) => s.stack[s.stack.length - 1].kind);
  useEffect(() => close, [root, top]);
  if (!open) return null;
  // ids 与 anchor 换了（重新打开）时重挂，开始新的撤销合并
  return <TagEditor key={`${open.ids.join(",")}@${open.anchor.x},${open.anchor.y}`} ids={open.ids} anchor={open.anchor} onClose={close} />;
}
