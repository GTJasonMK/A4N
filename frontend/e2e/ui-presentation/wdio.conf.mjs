import { execFileSync } from "node:child_process";
import { mkdir, mkdtemp, rm } from "node:fs/promises";
import { join } from "node:path";
import { startVite, stopProcess } from "../process.mjs";
import { cleanUiFixtures } from "./fixtures.mjs";
import {
  cleanPageAuditMediaFixtures,
  preparePageAuditMediaFixtures,
} from "../ui-page-audit/media-fixtures.mjs";
import { fileURLToPath } from "node:url";

import { config as browserConfig } from "../video-mode-switch/wdio.conf.mjs";

process.env.A4N_UI_FIXTURE_PATH ??= fileURLToPath(new URL("../../../.dev-runtime/ui-pages/ui-audit-fixtures.json", import.meta.url));
process.env.A4N_UI_VITE_CONFIG ??= fileURLToPath(new URL("../ui-page-audit/vite.config.mjs", import.meta.url));
process.env.A4N_DISABLE_VITE_HMR ??= "1";
const port = Number(process.env.A4N_UI_PORT ?? 4187);
const baseUrl = `http://127.0.0.1:${port}`;
const targetRoot = fileURLToPath(new URL("../../../target/", import.meta.url));
let server;
let moduleDirectory;

export const config = {
  ...browserConfig,
  baseUrl,
  maxInstances: 1,
  specs: ["./ui-presentation.e2e.mjs", "./ui-controls.e2e.mjs", "./ui-visual.e2e.mjs"],
  onPrepare: async () => {
    await preparePageAuditMediaFixtures();
    try {
      await mkdir(targetRoot, { recursive: true });
      moduleDirectory = await mkdtemp(join(targetRoot, "ui-audit-modules-"));
      execFileSync(process.execPath, [
        fileURLToPath(new URL("../../../scripts/dev/build-capability-frontend-modules.mjs", import.meta.url)),
        "--package-set", "full", "--output", moduleDirectory,
      ], { stdio: "inherit" });
      server = await startVite(port, "/", { A4N_UI_CAPABILITY_MODULE_DIR: moduleDirectory }, {
        preview: process.env.A4N_UI_VITE_PREVIEW === "1",
      });
    } catch (error) {
      if (moduleDirectory) {
        await rm(moduleDirectory, { recursive: true });
        moduleDirectory = undefined;
      }
      await cleanPageAuditMediaFixtures();
      throw error;
    }
  },
  onComplete: async () => {
    try {
      await stopProcess(server);
    } finally {
      try {
        if (moduleDirectory) await rm(moduleDirectory, { recursive: true });
        await cleanPageAuditMediaFixtures();
      } finally {
        await cleanUiFixtures();
      }
    }
  },
};
