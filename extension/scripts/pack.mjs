// 把 extension/dist/ 打成商店用的 zip（去掉 manifest 里的开发 key）。
// 构建由 `npm run ext:pack` 先做，这里只打包。仅 macOS（用系统 ditto，不新增依赖）。
import { execFileSync } from "node:child_process";
import { cpSync, existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { manifestForStore } from "./manifestForStore.mjs";

if (process.platform !== "darwin") {
  console.error("ext:pack 目前只支持 macOS（依赖系统 ditto）");
  process.exit(1);
}

const ext = fileURLToPath(new URL("..", import.meta.url));
const dist = join(ext, "dist");
const manifestPath = join(dist, "manifest.json");
if (!existsSync(manifestPath)) {
  console.error("找不到 extension/dist/manifest.json，请先运行 npm run ext:build（或直接用 npm run ext:pack）");
  process.exit(1);
}

const stage = mkdtempSync(join(tmpdir(), "glance-ext-"));
try {
  cpSync(dist, stage, { recursive: true });
  const text = manifestForStore(readFileSync(join(stage, "manifest.json"), "utf8"));
  writeFileSync(join(stage, "manifest.json"), text);
  const version = JSON.parse(text).version;

  const walk = (d) =>
    readdirSync(d).flatMap((n) => {
      const p = join(d, n);
      return statSync(p).isDirectory() ? walk(p) : [p];
    });
  if (walk(stage).some((p) => p.endsWith("dev-key.txt"))) {
    console.error("包里含有 dev-key.txt，中止");
    process.exit(1);
  }

  const zip = join(ext, `glance-extension-${version}.zip`);
  rmSync(zip, { force: true });
  execFileSync("ditto", ["-c", "-k", "--norsrc", "--noextattr", "--noqtn", stage, zip]);
  console.log(`已生成 ${zip}`);
} finally {
  rmSync(stage, { recursive: true, force: true });
}
