import { libraryAdd } from "../ipc/api";
import { t } from "../i18n";
import { showToast } from "../stores/toast";
import { askName } from "../views/common/NamePrompt";
import { pickDirectory } from "./fileOps";
import { libErrorText, openLibrary } from "./libraryActions";

/** 首页“新建素材库”：选放在哪个文件夹里 → 起名 → 新建并登记，成功后直接打开。任何一步取消都不做事。 */
export async function createLibrary(): Promise<void> {
  const parent = await pickDirectory();
  if (parent === null) return;
  const name = await askName({ title: t("library.newTitle"), confirm: t("library.newConfirm") });
  if (name === null) return;
  try {
    const info = await libraryAdd({ kind: "new", parent, name });
    showToast({ text: t("library.added", { name: info.name }) });
    await openLibrary(info.id);
  } catch (err) {
    showToast({ text: libErrorText(err) });
  }
}
