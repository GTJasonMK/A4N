#!/usr/bin/env node
import fs from "node:fs";
import path from "node:path";
import { execFileSync, spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const scriptDir = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(scriptDir, "../..");
const frontend = path.join(root, "frontend");
const vite = path.join(frontend, "node_modules/vite/bin/vite.js");
const config = path.join(scriptDir, "vite-capability-module.config.mjs");
const catalogPath = path.join(root, "crates/process/a4n-capability-catalog/capability-package-catalog.json");
const catalog = JSON.parse(fs.readFileSync(catalogPath, "utf8"));

function requiredValue(args, name) {
  const index = args.indexOf(name);
  if (index < 0 || !args[index + 1]?.trim()) throw new Error(`${name} 需要参数`);
  return args[index + 1];
}

function selection(packageSet) {
  return JSON.parse(execFileSync("ruby", [
    path.join(root, "scripts/release_manifest.rb"),
    "selection",
    "--package-set",
    packageSet,
  ], { cwd: root, encoding: "utf8" }));
}

function main() {
  const args = process.argv.slice(2);
  if (args.includes("--help")) {
    console.log("用法: build-capability-frontend-modules.mjs --package-set SET --output DIR");
    return;
  }
  const packageSet = requiredValue(args, "--package-set");
  const output = path.resolve(root, requiredValue(args, "--output"));
  const selected = selection(packageSet);
  const modules = catalog.frontend_modules.filter((module) => selected.packages.includes(module.package_id));
  const buildRoot = path.join(path.dirname(output), `.a4n-capability-module-build-${process.pid}`);
  fs.mkdirSync(buildRoot, { recursive: true });
  try {
    for (const module of modules) {
      const moduleOutput = path.join(buildRoot, `${module.id}.out`);
      const moduleEntry = path.join(buildRoot, `${module.id}.entry.ts`);
      const source = path.join(frontend, module.source);
      fs.writeFileSync(moduleEntry, `export { ${module.export_name} as default } from ${JSON.stringify(source)};\n`);
      const result = spawnSync(process.execPath, [vite, "build", "--config", config], {
        cwd: frontend,
        env: {
          ...process.env,
          NODE_ENV: "production",
          A4N_CAPABILITY_MODULE_ENTRY: moduleEntry,
          A4N_CAPABILITY_MODULE_OUT: moduleOutput,
        },
        stdio: "inherit",
      });
      if (result.error) throw result.error;
      if (result.status !== 0) throw new Error(`能力模块 ${module.id} 构建失败`);
      const artifact = path.join(moduleOutput, "module.js");
      const outputFiles = fs.readdirSync(moduleOutput);
      if (!fs.statSync(artifact).isFile() || fs.statSync(artifact).size === 0 ||
          outputFiles.length !== 1 || outputFiles[0] !== "module.js") {
        throw new Error(`能力模块 ${module.id} 必须只生成一个非空 module.js`);
      }
      const destination = path.join(output, "frontend", module.id, "module.js");
      fs.mkdirSync(path.dirname(destination), { recursive: true });
      fs.copyFileSync(artifact, destination);
      console.log(`能力模块 ${module.id}: ${fs.statSync(destination).size} bytes`);
    }
    if (modules.length === 0) console.log(`能力集合 ${packageSet} 没有可独立交付的前端模块`);
  } finally {
    fs.rmSync(buildRoot, { recursive: true, force: true });
  }
}

try {
  main();
} catch (error) {
  console.error(`能力模块构建失败: ${error.message}`);
  process.exitCode = 1;
}
