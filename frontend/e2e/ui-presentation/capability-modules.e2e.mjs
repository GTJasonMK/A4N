import assert from "node:assert/strict";
import { installUiFixtures } from "./fixtures.mjs";

describe("Installed frontend modules", () => {
  it("shows settings panels only while their modules are available", async () => {
    await installUiFixtures(browser, { capabilityModules: [] });
    await browser.setWindowSize(1024, 900);
    await browser.url("/settings#prompt");
    await browser.waitUntil(async () => new URL(await browser.getUrl()).hash === "#llm");
    const promptTab = () => $('//nav//button[normalize-space()="提示词"]');
    const agentTab = () => $('//nav//button[normalize-space()="Agent 技能"]');
    assert.equal(await promptTab().isExisting(), false);
    assert.equal(await agentTab().isExisting(), false);
    assert.deepEqual(await browser.execute(() => window.__uiAudit.moduleRequests), []);

    await browser.execute(() => {
      window.__uiAudit.fixtures.capabilityModules = [
        { module_id: "prompt-settings", package_id: "ai-workflow", manifest_sha256: "a".repeat(64), routes: [], settings_tab: "prompt" },
        { module_id: "agent-settings", package_id: "agent", manifest_sha256: "a".repeat(64), routes: [], settings_tab: "agent" },
      ];
      window.dispatchEvent(new Event("a4n-capability-modules-changed"));
    });
    await promptTab().waitForDisplayed();
    await agentTab().waitForDisplayed();
    assert.deepEqual(await browser.execute(() => window.__uiAudit.moduleRequests), []);
    await browser.execute((button) => button.focus(), await promptTab());
    await browser.keys("Enter");
    await $('//button[contains(.,"写作提示词")]').waitForDisplayed();
    for (const width of [1024, 390]) {
      await browser.setWindowSize(width, 900);
      await browser.waitUntil(() => browser.execute((expected) => innerWidth === expected, width));
      assert.equal(await browser.execute(() =>
        document.documentElement.scrollWidth - document.documentElement.clientWidth), 0);
    }
    assert.deepEqual(await browser.execute(() => window.__uiAudit.moduleRequests), [
      { moduleId: "prompt-settings", manifestSha256: "a".repeat(64) },
    ]);
    await browser.execute(() => {
      window.__uiAudit.fixtures.capabilityModules = [];
      window.dispatchEvent(new Event("a4n-capability-modules-changed"));
    });
    await browser.waitUntil(async () => new URL(await browser.getUrl()).hash === "#llm");
    await browser.setWindowSize(1024, 900);
    assert.equal(await promptTab().isExisting(), false);
    assert.equal(await agentTab().isExisting(), false);
    assert.deepEqual(await browser.execute(() => window.__uiAudit.errors), []);
  });

  it("reloads a capability route when the build changes and removes it on disable", async () => {
    await installUiFixtures(browser);
    await browser.url("/");
    await $(".a4n-home-content").waitForDisplayed();
    await $(".a4n-status-bar-orb").click();
    const agentEntry = $('button[aria-label="查看 Agent 工作状态"]');
    await agentEntry.waitForDisplayed();
    assert.deepEqual(await browser.execute(() => window.__uiAudit.moduleRequests), []);

    await browser.url("/agents");
    const agentPage = () => $(".agent-monitor-page-header");
    const waitForAgent = async () => {
      try {
        await agentPage().waitForDisplayed();
      } catch (cause) {
        const state = await browser.execute(() => ({
          url: location.href,
          page: document.body.innerText.slice(0, 1000),
          details: document.querySelector("details")?.textContent?.slice(0, 2000),
          modules: window.__uiAudit?.moduleRequests,
          errors: window.__uiAudit?.errors,
        }));
        const logs = await browser.getLogs("browser").catch(() => []);
        throw new Error(`Agent 页面未加载 ${JSON.stringify({ ...state, logs })}`, { cause });
      }
    };
    await waitForAgent();
    assert.deepEqual(await browser.execute(() => window.__uiAudit.moduleRequests), [
      { moduleId: "agent", manifestSha256: "a".repeat(64) },
    ]);
    await browser.execute(() => {
      window.__uiAudit.previousAgentPage = document.querySelector(".agent-monitor-page-header");
      const agent = window.__uiAudit.fixtures.capabilityModules.find((module) => module.module_id === "agent");
      agent.manifest_sha256 = "b".repeat(64);
      window.dispatchEvent(new Event("a4n-capability-modules-changed"));
    });
    await browser.waitUntil(() => browser.execute(() =>
      window.__uiAudit.moduleRequests.filter((request) => request.moduleId === "agent").length === 2));
    assert.deepEqual(await browser.execute(() => window.__uiAudit.moduleRequests.at(-1)),
      { moduleId: "agent", manifestSha256: "b".repeat(64) });
    await browser.waitUntil(() => browser.execute(() => !window.__uiAudit.previousAgentPage.isConnected));
    await waitForAgent();

    await browser.execute(() => {
      window.__uiAudit.fixtures.capabilityModules = [];
      window.dispatchEvent(new Event("a4n-capability-modules-changed"));
    });
    await browser.waitUntil(async () => new URL(await browser.getUrl()).pathname === "/");
    await $(".a4n-home-content").waitForDisplayed();
    await $(".a4n-status-bar-orb").click();
    await $("#a4n-status-bar-panel").waitForDisplayed();
    assert.equal(await agentEntry.isExisting(), false);
    assert.equal(await agentPage().isExisting(), false);
    assert.deepEqual(await browser.execute(() => window.__uiAudit.errors), []);
  });
});
