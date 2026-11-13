import { startVite, stopProcess } from "../process.mjs";
import { mkdirSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";

const host = "127.0.0.1";
const port = 4176;
const baseUrl = `http://${host}:${port}`;
const chromiumBinary = process.env.A4N_WDIO_CHROMIUM_BINARY ?? "/usr/bin/chromium";
const chromedriverBinary = process.env.A4N_WDIO_CHROMEDRIVER_BINARY ?? "/usr/bin/chromedriver";
let viteProcess;

export const config = {
  runner: "local",
  specs: ["./canvas-starter.e2e.mjs"],
  maxInstances: 1,
  capabilities: [{
    browserName: "chrome",
    "wdio:chromedriverOptions": { binary: chromedriverBinary },
    "goog:chromeOptions": {
      binary: chromiumBinary,
      args: ["--headless=new", "--no-sandbox", "--disable-dev-shm-usage", "--window-size=1440,1000"],
    },
  }],
  framework: "mocha",
  reporters: ["spec"],
  mochaOpts: { timeout: 60_000 },
  waitforTimeout: 20_000,
  logLevel: "warn",
  baseUrl,
  afterTest: async (_test, _context, { passed }) => {
    if (passed) return;
    const directory = resolve(process.cwd(), "../data/provider-cleanup-canvas-browser");
    mkdirSync(directory, { recursive: true });
    await browser.saveScreenshot(resolve(directory, "failure.png"));
    writeFileSync(resolve(directory, "failure.html"), await browser.getPageSource());
    writeFileSync(resolve(directory, "failure.json"), JSON.stringify({
      graph: await browser.execute(() => window.__A4N_CANVAS_STARTER_E2E__?.getGraph()),
      calls: await browser.execute(() => window.__A4N_CANVAS_STARTER_E2E__?.calls),
      console: await browser.getLogs("browser"),
    }, null, 2));
  },
  onPrepare: async () => {
    viteProcess = await startVite(port, "/e2e/canvas-starter/", {
      VITE_A4N_API_TRANSPORT: "tauri",
    });
  },
  onComplete: () => stopProcess(viteProcess),
};
