import assert from "node:assert/strict";
import { mkdir, writeFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { remote } from "webdriverio";
import { startVite, stopProcess } from "../process.mjs";

const artifacts = process.env.A4N_PACKAGE_BROWSER_OUTPUT ?? fileURLToPath(new URL("../../../data/package-installation-browser/", import.meta.url));
const port = process.env.VITE_PORT ?? "4198";
const vite = await startVite(port, "/e2e/package-lifecycle/", {
  VITE_A4N_API_TRANSPORT: "tauri", A4N_DISABLE_VITE_HMR: "1",
});
let browser;
const checks = [];
try {
  await mkdir(artifacts, { recursive: true });
  browser = await remote({ logLevel: "error", capabilities: {
    browserName: "chrome", "wdio:chromedriverOptions": { binary: "/usr/bin/chromedriver" },
    "goog:loggingPrefs": { browser: "ALL" },
    "goog:chromeOptions": { binary: "/usr/bin/chromium", args: ["--headless=new", "--no-sandbox", "--disable-dev-shm-usage"] },
  } });
  const card = (id) => browser.$(`li[data-package-id="${id}"]`);
  const button = (id, text) => card(id).$(`button*=${text}`);
  const waitText = async (text) => browser.waitUntil(async () => (await browser.$("body").getText()).includes(text));
  for (const width of [1440, 390]) {
    await browser.setWindowSize(width, 1000);
    await browser.url(`http://127.0.0.1:${port}/e2e/package-lifecycle/`);
    await (await card("video")).waitForDisplayed({ timeout: 30_000 });
    assert.equal(await (await card("video")).$("button[data-package-lifecycle]").isEnabled(), false);
    await browser.$("button=获取功能包").click();
    await (await button("video", "安装 2.0.0")).waitForClickable();
    await (await button("video", "安装 2.0.0")).click();
    await waitText("25%");
    await (await button("video", "取消下载")).click();
    await waitText("下载已取消");
    await (await button("video", "继续下载")).click();
    await browser.waitUntil(() => browser.execute(() => window.packageFixture.state.pending != null));
    const requests = await browser.execute(() => window.packageFixture.state.calls.filter((call) => call.command === "install_registry_package").map((call) => call.args.input));
    assert.equal(requests.length, 2);
    assert.equal(requests[0].operation_id, requests[1].operation_id);
    assert.equal(requests[1].resume, true);
    await browser.execute(() => window.packageFixture.finish());
    await browser.waitUntil(async () => await (await card("video")).getAttribute("data-installation") === "installed");
    for (const [label, hostState, refreshes] of [["启用", "enabled", 1], ["停用", "disabled", 2]]) {
      const lifecycle = await button("video", label);
      await lifecycle.waitForClickable();
      await browser.execute((element) => element.focus(), lifecycle);
      await browser.keys("Enter");
      await browser.waitUntil(async () => await (await card("video")).getAttribute("data-host-state") === hostState);
      assert.equal(await browser.execute(() => window.packageFixture.state.moduleRefreshes), refreshes);
    }
    await (await button("manga", "更新 2.0.0")).click();
    await browser.waitUntil(() => browser.execute(() => window.packageFixture.state.pending != null));
    await browser.execute(() => window.packageFixture.finish());
    await browser.waitUntil(async () => (await (await card("manga")).getText()).includes("2.0.0"));
    await (await button("manga", "回滚")).click();
    await browser.waitUntil(async () => (await (await card("manga")).getText()).includes("1.0.0"));
    for (const id of ["image-generation", "embedding-api"]) {
      await (await button(id, "安装 2.0.0")).click();
      await browser.waitUntil(() => browser.execute(() => window.packageFixture.state.pending != null));
      await browser.execute(() => window.packageFixture.finish());
      await browser.waitUntil(async () => await (await card(id)).getAttribute("data-installation") === "installed");
    }
    assert.equal(await (await card("embedding-local")).getAttribute("data-installation"), "missing");
    for (const id of ["video", "image-generation", "embedding-api"]) {
      await (await button(id, "移除")).click();
      const dialog = await browser.$('[role="dialog"]');
      await dialog.waitForDisplayed();
      assert.match(await dialog.getText(), /项目和创作内容会保留/);
      await dialog.$("button=移除").click();
      await browser.waitUntil(async () => await (await card(id)).getAttribute("data-installation") === "missing");
    }
    assert.equal(await (await card("ai-workflow")).getAttribute("data-host-state"), "enabled");
    await browser.execute(() => { window.packageFixture.state.failRegistry = true; });
    await browser.$("button=获取功能包").click();
    await waitText("签名索引已过期");
    const overflow = await browser.execute(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    assert.equal(overflow, 0);
    await browser.keys("Tab");
    assert.equal(await browser.execute(() => document.activeElement?.tagName), "BUTTON");
    await browser.saveScreenshot(`${artifacts}/packages-${width}.png`);
    checks.push({ width, passed: true, horizontalOverflow: overflow, installs: requests.length + 2,
      imageInstallationIndependent: true, embeddingInstallationIndependent: true });
  }
  await writeFile(`${artifacts}/verification.json`, JSON.stringify({ success: true, transport: "mock native bridge", checks }, null, 2));
  console.log(JSON.stringify({ success: true, checks, artifacts }));
} catch (error) {
  if (browser) {
    await browser.saveScreenshot(`${artifacts}/failure.png`);
    await writeFile(`${artifacts}/failure.json`, JSON.stringify({
      error: String(error), body: await browser.$("body").getText(), logs: await browser.getLogs("browser"),
    }, null, 2));
  }
  throw error;
} finally {
  await browser?.deleteSession();
  await stopProcess(vite);
}
