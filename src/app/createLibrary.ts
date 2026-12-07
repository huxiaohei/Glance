import { libraryAdd } from "../ipc/api";
import { t } from "../i18n";
import { showToast } from "../stores/toast";
import { askName } from "../views/common/NamePrompt";
import { pickDirectory } from "./fileOps";
import { openFolder } from "./openFolder";
import { libErrorText } from "./libraryActions";

/** 首页“新建素材库”：选放在哪个文件夹里 → 起名 → 新建并登记，成功后直接打开。任何一步取消都不做事。 */
export async function createLibrary(): Promise<void> {
  const parent = await pickDirectory();
  if (parent === null) return;
  const name = await askName({ title: t("library.newTitle"), confirm: t("library.newConfirm") });
  if (name === null) return;
  let info;
  try {
    info = await libraryAdd({ kind: "new", parent, name });
  } catch (err) {
    showToast({ text: libErrorText(err) });
    return;
  }
  showToast({ text: t("library.added", { name: info.name }) });
  // 直接用应答里的路径打开（原样传回是已登记的路径例外），不依赖 libraries 事件是否先到
  try {
    await openFolder(info.path);
  } catch {
    // 登记已成功；打开失败不盖掉“已添加”的提示
  }
}
