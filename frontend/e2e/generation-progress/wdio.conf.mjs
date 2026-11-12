import { config as base } from "../video-mode-switch/wdio.conf.mjs";
import { startVite, stopProcess } from "../process.mjs";
const port = Number(process.env.A4N_PROGRESS_TEST_PORT ?? 4293);
let server;
export const config = {
  ...base,
  baseUrl: `http://127.0.0.1:${port}`,
  specs: ["./progress.e2e.mjs"],
  onPrepare: async () => { server = await startVite(port, "/e2e/generation-progress/"); },
  onComplete: () => stopProcess(server),
};
