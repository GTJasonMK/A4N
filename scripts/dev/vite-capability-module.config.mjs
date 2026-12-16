import path from "node:path";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import { createFrontendSharedRuntimePlugin, readFrontendRuntime } from "./frontend-shared-runtime.mjs";

const frontendRoot = path.resolve(fileURLToPath(new URL("../../frontend", import.meta.url)));
const runtimeVersion = readFrontendRuntime(frontendRoot).version;
const frontendRequire = createRequire(path.join(frontendRoot, "package.json"));
const { defineConfig } = frontendRequire("vite");
const reactPluginModule = frontendRequire("@vitejs/plugin-react");
const react = reactPluginModule.default ?? reactPluginModule;

const entry = process.env.A4N_CAPABILITY_MODULE_ENTRY;
const output = process.env.A4N_CAPABILITY_MODULE_OUT;
if (!entry || !output) {
  throw new Error("能力模块构建缺少入口或输出目录");
}

export default defineConfig({
  root: frontendRoot,
  plugins: [
    createFrontendSharedRuntimePlugin(frontendRoot, { externalize: true }),
    react(),
    {
      name: "a4n-inline-capability-module-css",
      generateBundle: {
        order: "post",
        handler(_options, bundle) {
          const stylesheet = Object.values(bundle).find(
            (asset) => asset.type === "asset" && asset.fileName.endsWith(".css"),
          );
          const module = Object.values(bundle).find(
            (asset) => asset.type === "chunk" && asset.fileName === "module.js",
          );
          if (!module) throw new Error("能力模块未生成 module.js");
          module.code = `// a4n-frontend-runtime:${runtimeVersion}\n${module.code}`;
          if (!stylesheet) return;
          const source = typeof stylesheet.source === "string"
            ? stylesheet.source
            : Buffer.from(stylesheet.source).toString("utf8");
          module.code += `\nexport const __a4nStylesheet = ${JSON.stringify(source)};\n`;
          delete bundle[stylesheet.fileName];
        },
      },
    },
  ],
  define: {
    "process.env.NODE_ENV": JSON.stringify("production"),
    __A4N_BUILD_VIDEO__: "true",
    __A4N_BUILD_CANVAS__: "true",
    __A4N_BUILD_MANGA__: "true",
    __A4N_BUILD_GALGAME__: "true",
    __A4N_BUILD_AGENT__: "true",
    __A4N_BUILD_LINEAGE__: "true",
    __A4N_BUILD_NOVEL__: "true",
    __A4N_PACKAGES__: "[]",
  },
  build: {
    outDir: output,
    emptyOutDir: true,
    assetsInlineLimit: Number.MAX_SAFE_INTEGER,
    lib: {
      entry,
      formats: ["es"],
      fileName: () => "module.js",
    },
    rollupOptions: {
      output: { inlineDynamicImports: true },
    },
  },
});
