// 扩展主构建：后台（ES 模块）、弹层页、选项页，并把清单、语言包、图标原样拷进 dist。
// 正式构建：`npm run ext:build`；开发构建（连 app.glance.collector.dev）：`npm run ext:build:dev`。
import { defineConfig } from "vite";
import { cpSync } from "node:fs";
import { resolve } from "node:path";

const root = import.meta.dirname;

export default defineConfig({
  root,
  base: "./",
  publicDir: false,
  plugins: [
    {
      name: "copy-static",
      closeBundle() {
        const out = resolve(root, "dist");
        cpSync(resolve(root, "manifest.json"), resolve(out, "manifest.json"));
        cpSync(resolve(root, "_locales"), resolve(out, "_locales"), { recursive: true });
        cpSync(resolve(root, "icons"), resolve(out, "icons"), { recursive: true });
      },
    },
  ],
  build: {
    outDir: resolve(root, "dist"),
    emptyOutDir: true,
    target: "es2022",
    minify: false,
    modulePreload: false,
    rollupOptions: {
      input: {
        background: resolve(root, "src/background/main.ts"),
        popup: resolve(root, "popup.html"),
        options: resolve(root, "options.html"),
      },
      output: {
        entryFileNames: "[name].js",
        chunkFileNames: "chunks/[name]-[hash].js",
        assetFileNames: "assets/[name]-[hash][extname]",
      },
    },
  },
});
