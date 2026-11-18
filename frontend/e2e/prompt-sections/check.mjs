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
  const panel = () => browser.$('[role="tabpanel"]:not([hidden])');
  const button = (text) => browser.$(`button=${text}`);
  const tab = async (text) => { const item = await browser.$(`[role="tab"]=${text}`); await click(item); assert.equal(await item.getAttribute("aria-selected"), "true"); };
  const input = async (root, text, kind = "input") => {
    for (const label of await root.$$("label")) {
      const child = await label.$(kind);
      if (await child.isExisting() && (await label.getText()).trim().split("\n")[0] === text) return child;
    }
    throw new Error(`Missing labeled ${kind}: ${text}`);
  };
  const choose = async (element, text) => { await click(element); await click(await browser.$(`[role="option"]=${text}`)); };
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
    const search = await browser.$('input[type="search"]'); await search.waitForEnabled({ timeout: 20000 });
    await search.setValue("chapter_video_first_frame_prompts");
    await click(await browser.$("button*=章节视频首帧"));
    await browser.$('[role="tablist"]').waitForDisplayed({ timeout: 15000 });
  };
  const save = async () => { await click(await button("保存")); await browser.waitUntil(async () => !(await button("保存").isEnabled()) && !(await browser.$("body").getText()).includes("装配有未保存修改"), { timeout: 15000 }); };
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
  await snapshot("default", await browser.$('[role="tablist"]'));
  await click(await button("展开为可编辑分区"));
  const before = (await panel().$$("article")).length;
  assert(before >= 1);
  const sectionPicker = await browser.$('[role="combobox"][aria-label="添加分区"]');
  await choose(sectionPicker, "执行步骤");
  let cards = await panel().$$("article");
  const added = cards.at(-1);
  assert.equal(await button("保存").isEnabled(), false);
  await (await input(added, "分区名称")).setValue("我的检查步骤");
  await (await input(added, "具体说明", "textarea")).setValue("先确认人物与场景，再检查动作连续性。保留原文中已经确定的事实。");
  await click(await added.$('button[aria-label="上移"]'));
  cards = await panel().$$("article");
  assert.equal(cards.length, before + 1);
  const titles = [];
  for (const card of cards) titles.push(await (await input(card, "分区名称")).getValue());
  assert(titles.indexOf("我的检查步骤") < titles.length - 1);
  await choose(sectionPicker, "示例");
  const removed = (await panel().$$("article")).at(-1);
  await click(await removed.$('button[aria-label="删除"]'));
  assert.equal((await panel().$$("article")).length, before + 1);
  await choose(sectionPicker, "内容与风格要求");
  const disabled = (await panel().$$("article")).at(-1);
  await (await input(disabled, "具体说明", "textarea")).setValue("此分区已停用，不能进入实际请求。");
  await click(await disabled.$('input[type="checkbox"]'));
  await snapshot("sections", added);
  checks.push("named sections: convert, add, edit, reorder, delete, disable");
  await tab("参考资料");
  assert.match(await panel().getText(), /选择项目/);
  checks.push("reference material empty state");
  await tab("输出内容");
  const required = await browser.$('section[aria-label="功能需要的结果"]');
  assert.match(await required.getText(), /画面列表/);
  const guide = await input(required, "画面列表的填写说明", "textarea");
  await guide.setValue("仅填写当前目标片段的首帧，不要生成其他画面。");
  const nested = await required.$("summary=展开内部字段");
  await click(nested);
  assert.match(await required.getText(), /图片生成提示词/);
  await (await input(required, "图片生成提示词的填写说明", "textarea")).setValue("写清人物姿态、空间关系和光线。");
  await snapshot("required-output", await required.$("h5"));
  await click(await button("添加字段"));
  const extra = (await panel().$$("article")).at(-1);
  await (await input(extra, "字段名称")).setValue("创作说明");
  const meaning = await input(extra, "字段含义", "textarea");
  await meaning.setValue("简要说明当前构图的创作依据。");
  await choose(await extra.$('[role="combobox"]'), "文字列表");
  await click(await extra.$('input[type="checkbox"]'));
  assert.doesNotMatch(await panel().getText(), /功能字段名|JSON Pointer|schema 和 projection/);
  const sampleSummary = await panel().$("summary=试填一份模型结果（可选）");
  await click(sampleSummary);
  await click(await button("生成一份样例"));
  const sample = await input(await panel(), "模型输出样例 JSON", "textarea");
  const parsedSample = JSON.parse(await sample.getValue());
  assert(parsedSample.result.frames[0].frame_prompt);
  assert(Array.isArray(parsedSample.创作说明));
  await click(await button("检查样例并预览结果"));
  await browser.waitUntil(async () => (await panel().getText()).includes("交给当前功能的结果"), { timeout: 10000 });
  await fill(sample, '{"result":{}}');
  await click(await button("检查样例并预览结果"));
  await browser.waitUntil(async () => (await panel().getText()).includes("不符合"), { timeout: 10000 });
  await snapshot("invalid-sample", await panel().$('[role="alert"]'));
  checks.push("required fields retained, editable meanings, extra fields, valid and invalid samples");
  await snapshot("output", extra);
  await click(await button("高级 JSON 设置"));
  const advanced = await input(await panel(), "完整输出 JSON（高级设置）", "textarea");
  const original = await advanced.getValue();
  await fill(advanced, "{");
  assert.equal(await button("保存").isEnabled(), false);
  await click(await button("改用字段清单"));
  assert.equal(await advanced.getValue(), "{");
  const complex = JSON.parse(original); complex.schema.properties.创作说明.minItems = 2;
  await fill(advanced, JSON.stringify(complex));
  await click(await button("改用字段清单"));
  assert.equal(JSON.parse(await advanced.getValue()).schema.properties.创作说明.minItems, 2);
  await fill(advanced, original);
  await click(await button("改用字段清单"));
  assert.equal(await (await input((await panel().$$("article"))[0], "字段名称")).getValue(), "创作说明");
  await save();
  await snapshot("saved", await button("保存"));
  checks.push("advanced mode preserves invalid and complex drafts, reversible conversion and save");
  await browser.refresh(); await openPrompt();
  const restoredTitles = [];
  for (const card of await panel().$$("article")) restoredTitles.push(await (await input(card, "分区名称")).getValue());
  assert(restoredTitles.includes("我的检查步骤"));
  await tab("输出内容");
  assert.equal(await (await input(await browser.$('section[aria-label="功能需要的结果"]'), "画面列表的填写说明", "textarea")).getValue(), "仅填写当前目标片段的首帧，不要生成其他画面。");
  const restoredExtra = (await panel().$$("article"))[0];
  assert.equal(await (await input(restoredExtra, "字段名称")).getValue(), "创作说明");
  assert.equal(await restoredExtra.$('input[type="checkbox"]').isSelected(), false);
  await tab("预览");
  const preview = await panel().getText();
  assert.match(preview, /## 我的检查步骤/);
  assert.doesNotMatch(preview, /此分区已停用/);
  assert.match(preview, /写清人物姿态、空间关系和光线/);
  checks.push("reload preserves all sections, required-field meanings and supplemental types; preview omits disabled sections");
  await browser.$('[role="tab"]=预览').click();
  await browser.keys("Home");
  assert.equal(await browser.$('[role="tab"]=任务与要求').getAttribute("aria-selected"), "true");
  await browser.keys("ArrowRight");
  assert.equal(await browser.$('[role="tab"]=参考资料').getAttribute("aria-selected"), "true");
  checks.push("keyboard tab navigation");
  await writeFile(`${output}/report.json`, JSON.stringify({ success: true, checks, screenshots }, null, 2));
} catch (error) {
  if (browser) { await browser.saveScreenshot(`${output}/failure.png`); await writeFile(`${output}/failure.txt`, await browser.$("body").getText()); }
  throw error;
} finally {
  try { if (browser) await browser.deleteSession(); } finally { await stopProcess(server); }
}
