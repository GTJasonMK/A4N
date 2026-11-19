import assert from "node:assert/strict";
import { mkdir, writeFile } from "node:fs/promises";
import { createServer } from "node:net";
import { fileURLToPath } from "node:url";
import { remote } from "webdriverio";
import { startVite, stopProcess } from "../process.mjs";

const output = process.env.A4N_CUSTOM_UI_OUTPUT;
assert(output && process.env.A4N_CUSTOM_UI_SERVER && process.env.A4N_EVAL_PASSWORD, "Use an isolated Server and a disposable account");
delete process.env.TMPDIR;
await mkdir(output, { recursive: true });
const portProbe = createServer();
await new Promise((resolve) => portProbe.listen(0, "127.0.0.1", resolve));
const port = portProbe.address().port;
await new Promise((resolve) => portProbe.close(resolve));
const origin = `http://127.0.0.1:${port}`;
process.env.A4N_UI_VITE_CONFIG = fileURLToPath(new URL("./vite.config.mjs", import.meta.url));
const server = await startVite(port, "/", { A4N_DISABLE_VITE_HMR: "1", A4N_WEB_ADDR: new URL(process.env.A4N_CUSTOM_UI_SERVER).host });
let browser;
const checks = [];
const screenshots = [];
try {
  browser = await remote({ logLevel: "error", capabilities: { browserName: "chrome",
    "wdio:enforceWebDriverClassic": true,
    "wdio:chromedriverOptions": { binary: "/usr/bin/chromedriver" },
    "goog:chromeOptions": { binary: "/usr/bin/chromium", args: ["--headless=new", "--no-sandbox", "--disable-dev-shm-usage"] },
  } });
  const click = async (element) => { await element.scrollIntoView({ block: "center" }); await element.waitForClickable(); await element.click(); };
  const fill = async (element, value) => {
    await click(element); await browser.keys(["Control", "a"]); await browser.keys("Backspace"); await element.addValue(value);
    assert.equal(await element.getValue(), value);
  };
  const editor = () => browser.$("[data-prompt-editor]");
  const paragraphs = () => editor().$$("[data-prompt-paragraph]");
  const values = async () => Promise.all(Array.from(await paragraphs(), (part) => part.$("textarea").getValue()));
  const button = (text) => editor().$(`button=${text}`);
  const clean = async () => browser.waitUntil(async () => (await editor().$('[role="status"]').getText()) === "已保存", { timeout: 15000 });
  const snapshot = async (name, element) => {
    for (const width of [1440, 1024, 390]) {
      await browser.setWindowSize(width, 1100);
      if (element) await element.scrollIntoView({ block: "center" });
      const overflow = await browser.execute(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
      assert.equal(overflow, 0, `${name} overflows at ${width}px`);
      const path = `${output}/${name}-${width}.png`;
      await browser.saveScreenshot(path); screenshots.push({ name, width, path, overflow });
    }
    await browser.setWindowSize(1440, 1100);
  };
  const openPrompt = async () => {
    const search = await browser.$('input[aria-label="按名称 / 标题 / 描述搜索"]');
    await search.waitForEnabled({ timeout: 20000 });
    await search.setValue("chapter_video_first_frame_prompts");
    await click(await browser.$("button*=章节视频首帧"));
    await editor().$("h3*=章节视频首帧").waitForDisplayed({ timeout: 15000 });
    await editor().$("textarea").waitForDisplayed();
  };
  await browser.setWindowSize(1440, 1100);
  await browser.url(origin);
  await browser.execute(() => localStorage.setItem("a4n:settings:locale", "zh-CN"));
  await browser.refresh();
  await browser.$('input[autocomplete="username"]').waitForDisplayed({ timeout: 20000 });
  await browser.$('input[autocomplete="username"]').setValue("novel-eval");
  await browser.$('input[type="password"]').setValue(process.env.A4N_EVAL_PASSWORD);
  await browser.$('button[type="submit"]').click();
  await browser.$(".a4n-home-content").waitForDisplayed({ timeout: 20000 });
  await browser.url(origin + "/settings#prompt-assembly");
  await openPrompt();
  await browser.waitUntil(async () => new URL(await browser.getUrl()).hash === "#prompt");
  assert.equal((await browser.$("nav").$$("button=提示词")).length, 1);
  assert.doesNotMatch(await browser.$(".a4n-settings-content").getText(), /调用装配|高级 JSON|字段映射|展开为可编辑分区/);
  const original = await values();
  assert(original.length > 1, "Prompt must open as paragraphs immediately");
  assert.equal(await button("保存").isEnabled(), false);
  await snapshot("default", await editor().$("h3"));
  checks.push("one prompt entry opens editable paragraphs directly, including old settings links");

  const changed = original[0] + "\n分段编辑验收：按当前片段编写首帧。";
  await fill((await paragraphs())[0].$("textarea"), changed);
  await click(await button("保存")); await clean();
  const content = await browser.execute(async () => {
    const { promptList } = await import("/src/api/prompt.ts");
    return (await promptList()).find((item) => item.name === "chapter_video_first_frame_prompts").content;
  });
  assert(content.includes(changed));
  for (const untouched of original.slice(1)) assert(content.includes(untouched), "Unedited text must be preserved");
  checks.push("editing and saving a paragraph preserves all other text");

  await click(await button("添加一段"));
  const added = await (await paragraphs()).at(-1).$("textarea");
  await browser.waitUntil(async () => browser.execute((element) => document.activeElement === element, added));
  await fill(added, "补充要求：先检查人物动作，再检查画面构图。");
  await click(await editor().$(`button[aria-label="上移第 ${original.length + 1} 段"]`));
  assert.equal((await values()).at(-2), "补充要求：先检查人物动作，再检查画面构图。");
  await click(await editor().$(`button[aria-label="下移第 ${original.length} 段"]`));
  assert.equal((await values()).at(-1), "补充要求：先检查人物动作，再检查画面构图。");
  await click(await button("添加一段"));
  await fill((await paragraphs()).at(-1).$("textarea"), "待删除的段落。");
  await click(await editor().$(`button[aria-label="删除第 ${original.length + 2} 段"]`));
  assert(!(await values()).includes("待删除的段落。"));
  const saved = await values();
  await snapshot("editing", (await paragraphs()).at(-1));
  await click(await button("保存")); await clean();
  await browser.refresh(); await openPrompt();
  assert.deepEqual(await values(), saved);
  checks.push("add, focus, reorder, delete, save and reload preserve paragraph contents and order");

  const first = await (await paragraphs())[0].$("textarea");
  await fill(first, saved[0] + "\n尚未保存的草稿。");
  await fill(await browser.$('input[aria-label="按名称 / 标题 / 描述搜索"]'), "");
  const otherPrompt = await browser.$('[data-prompt-list] button:not([aria-current="true"])');
  await otherPrompt.waitForExist();
  await click(otherPrompt);
  await browser.$('[role="dialog"]').waitForDisplayed();
  await snapshot("unsaved", await browser.$('[role="dialog"]'));
  await browser.keys("Escape");
  await browser.$('[role="dialog"]').waitForExist({ reverse: true });
  assert((await first.getValue()).includes("尚未保存的草稿。"));
  await fill(first, saved[0]);
  await clean();
  await click(first); await browser.keys("Tab");
  assert.equal(await browser.execute(() => document.activeElement?.getAttribute("aria-label")), "上移第 2 段");
  assert.equal(await browser.execute(() => document.activeElement?.matches(":focus-visible")), true);
  checks.push("cancel switching keeps drafts; ordinary keyboard traversal has visible focus");

  await click(await button("恢复默认内容"));
  await browser.$('[role="dialog"]').waitForDisplayed();
  await click(await browser.$('[role="dialog"]').$("button=重置"));
  await clean();
  assert.deepEqual(await values(), original);
  await browser.refresh(); await openPrompt();
  assert.deepEqual(await values(), original);
  await snapshot("restored", await editor().$("h3"));
  checks.push("restore default requires confirmation and persists after reload");
  await writeFile(`${output}/report.json`, JSON.stringify({ success: true, checks, screenshots }, null, 2));
} catch (error) {
  await writeFile(`${output}/report.json`, JSON.stringify({ success: false, error: String(error), checks, screenshots }, null, 2));
  if (browser) { await browser.saveScreenshot(`${output}/failure.png`); await writeFile(`${output}/failure.txt`, await browser.$("body").getText()); }
  throw error;
} finally {
  try { if (browser) await browser.deleteSession(); } finally { await stopProcess(server); }
}
