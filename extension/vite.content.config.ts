// 页面脚本：单文件 IIFE（经典脚本，不能用 import）。要在主构建之后跑，所以不清空 dist。
import { defineConfig } from "vite";
import { resolve } from "node:path";

const root = import.meta.dirname;

export default defineConfig({
  root,
  publicDir: false,
  build: {
    outDir: resolve(root, "dist"),
    emptyOutDir: false,
    target: "es2022",
    minify: false,
    lib: {
      entry: resolve(root, "src/content/main.ts"),
      formats: ["iife"],
      name: "GlanceContent",
      fileName: () => "content.js",
    },
  },
});
