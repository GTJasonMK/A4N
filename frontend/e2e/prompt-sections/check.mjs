import assert from "node:assert/strict";
import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:net";
import { fileURLToPath } from "node:url";
import { remote } from "webdriverio";
import { startVite, stopProcess } from "../process.mjs";

const output = process.env.A4N_CUSTOM_UI_OUTPUT;
assert(output && process.env.A4N_CUSTOM_UI_SERVER && process.env.A4N_EVAL_PASSWORD, "Use an isolated Server and a disposable account");
await mkdir(output, { recursive: true });
const probe = createServer();
await new Promise((resolve) => probe.listen(0, "127.0.0.1", resolve));
const port = probe.address().port;
await new Promise((resolve) => probe.close(resolve));
const origin = `http://127.0.0.1:${port}`;
process.env.A4N_UI_VITE_CONFIG = fileURLToPath(new URL("./vite.config.mjs", import.meta.url));
const server = await startVite(port, "/", { A4N_DISABLE_VITE_HMR: "1", A4N_WEB_ADDR: new URL(process.env.A4N_CUSTOM_UI_SERVER).host });
let browser;
let browserTemporary;
const checks = [];
const screenshots = [];
try {
  browserTemporary = await mkdtemp(fileURLToPath(new URL("../../../../.prompt-ui-", import.meta.url)));
  process.env.TMPDIR = browserTemporary;
  browser = await remote({ logLevel: "error", capabilities: { browserName: "chrome",
    "wdio:enforceWebDriverClassic": true, "wdio:chromedriverOptions": { binary: "/usr/bin/chromedriver" },
    "goog:chromeOptions": { binary: "/usr/bin/chromium", args: ["--headless=new", "--no-sandbox", "--disable-dev-shm-usage"] },
  } });
  const downloads = `${output}/downloads`;
  await mkdir(downloads, { recursive: true });
  await browser.sendCommand("Browser.setDownloadBehavior", { behavior: "allow", downloadPath: downloads });
  const click = async (element) => { await element.scrollIntoView({ block: "center" }); await element.waitForClickable(); await element.click(); };
  const fill = async (element, value) => {
    await click(element); await browser.keys(["Control", "a"]); await browser.keys("Backspace"); await element.addValue(value);
    assert.equal(await element.getValue(), value);
  };
  const editor = () => browser.$("[data-prompt-editor]");
  const regions = () => editor().$$("[data-prompt-region]");
  const values = async () => Promise.all(Array.from(await regions(), (region) => region.$("textarea").getValue()));
  const button = (text) => editor().$(`button=${text}`);
  const clean = async () => browser.waitUntil(async () => (await editor().getAttribute("aria-busy")) === "false"
    && (await editor().$('[role="status"]').getText()) === "已保存", { timeout: 20000 });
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
    await search.waitForEnabled({ timeout: 20000 }); await search.setValue("canvas_text_transform");
    await click(await browser.$('[data-prompt-list]').$("button*=画布文本转换"));
    await editor().$("h3=画布文本转换").waitForDisplayed({ timeout: 15000 });
    await editor().$("textarea").waitForDisplayed();
  };
  const current = () => browser.execute(async () => {
    const { promptList } = await import("/src/api/prompt.ts");
    return (await promptList()).find((item) => item.name === "canvas_text_transform");
  });
  await browser.setWindowSize(1440, 1100); await browser.url(origin);
  await browser.execute(() => localStorage.setItem("a4n:settings:locale", "zh-CN")); await browser.refresh();
  await browser.$('input[autocomplete="username"]').waitForDisplayed({ timeout: 20000 });
  await browser.$('input[autocomplete="username"]').setValue("novel-eval");
  await browser.$('input[type="password"]').setValue(process.env.A4N_EVAL_PASSWORD);
  await browser.$('button[type="submit"]').click();
  await browser.$(".a4n-home-content").waitForDisplayed({ timeout: 20000 });
  await browser.url(origin + "/settings#prompt"); await openPrompt();
  const original = await values();
  assert(original.length >= 3); assert.equal(await button("保存").isEnabled(), false);
  await snapshot("regions", await editor().$("h3"));
  checks.push("named regions open with their own editable content and no inferred paragraph boundaries");

  const firstRegion = (await regions())[0];
  const regionName = await firstRegion.$("label").getText();
  await fill(firstRegion.$("textarea"), original[0] + "\n区域验收：保留当前任务的因果依据。");
  for (const action of [`恢复${regionName}默认内容`, `删除${regionName}`]) {
    const trigger = firstRegion.$(`button[aria-label="${action}"]`);
    await click(trigger);
    const dialog = await browser.$('[role="dialog"]'); await dialog.waitForDisplayed();
    await browser.keys("Tab");
    assert.equal(await browser.execute(() => Boolean(document.activeElement?.closest('[role="dialog"]'))), true);
    await browser.keys("Escape"); await dialog.waitForExist({ reverse: true });
    assert.equal((await values())[0], original[0] + "\n区域验收：保留当前任务的因果依据。");
  }
  await click(firstRegion.$(`button[aria-label="下移${regionName}"]`));
  assert.equal((await values())[1], original[0] + "\n区域验收：保留当前任务的因果依据。");
  await click(await button("添加区域"));
  const added = (await regions()).at(-1);
  await fill(added.$("textarea"), "补充方法：核对来源，再完成转换。");
  await added.$('input[type="checkbox"]').click();
  const retainedCount = (await regions()).length;
  await click(await button("添加区域"));
  const temporary = (await regions()).at(-1);
  const temporaryName = await temporary.$("label").getText();
  await click(temporary.$(`button[aria-label="删除${temporaryName}"]`));
  const deleteDialog = await browser.$('[role="dialog"]'); await deleteDialog.waitForDisplayed();
  await snapshot("region-removal-confirm", deleteDialog);
  await click(await deleteDialog.$("button=删除")); await deleteDialog.waitForExist({ reverse: true });
  assert.equal((await regions()).length, retainedCount);
  await click(await button("保存")); await clean();
  const saved = await current();
  assert(saved.definition.regions.some((region) => region.content.includes("补充方法") && region.enabled));
  const savedValues = await values();
  await browser.refresh(); await openPrompt(); assert.deepEqual(await values(), savedValues);
  checks.push("region editing, activation, ordering and additions survive save and reload");

  await click(await editor().$("summary=消息角色与顺序"));
  const firstMessage = await editor().$("[data-prompt-message]");
  await firstMessage.$("select").selectByAttribute("value", "assistant");
  await click(await editor().$('button[aria-label="下移第 1 条消息"]'));
  await click(await button("请求编辑"));
  const jsonDraft = await editor().$("[data-prompt-request-draft]");
  const definition = JSON.parse(await jsonDraft.getValue());
  assert.equal(definition.messages[0].source.kind, "input"); assert.equal(definition.messages[1].role, "assistant");
  const requestDraft = await jsonDraft.getValue();
  await fill(jsonDraft, "{invalid");
  await editor().$('[role="alert"]').waitForDisplayed();
  assert.equal(await button("区域编辑").isEnabled(), false);
  assert.equal(await button("保存").isEnabled(), false);
  assert.equal(await jsonDraft.getValue(), "{invalid");
  await snapshot("invalid-request", jsonDraft);
  await fill(jsonDraft, requestDraft); await click(await button("预览"));
  await fill(await editor().$("[data-prompt-preview-input]"), "将雨夜追逐整理为三条镜头。");
  await click(await editor().$("[data-prompt-preview-run]"));
  await browser.waitUntil(async () => (await editor().$("[data-prompt-preview-result]").getValue()).includes("雨夜追逐"), { timeout: 20000 });
  const preview = JSON.parse(await editor().$("[data-prompt-preview-result]").getValue());
  assert.equal(preview.messages[0].role, "user"); assert.equal(preview.messages[1].role, "assistant");
  await snapshot("compiled-preview", await editor().$("[data-prompt-preview-result]"));
  checks.push("request editing shares one draft with regions; malformed JSON remains recoverable and preview respects roles and order");

  await click(await editor().$("[data-prompt-trial-run]"));
  await editor().$("[data-prompt-trial-result]").waitForDisplayed({ timeout: 60000 });
  assert((await editor().$("[data-prompt-trial-result]").getValue()).length > 0);
  const firstTrialId = await editor().$("[data-prompt-trial-id]").getAttribute("data-prompt-trial-id");
  await click(await editor().$("[data-prompt-trial-run]"));
  await browser.waitUntil(async () => (await editor().$("[data-prompt-trial-id]").getAttribute("data-prompt-trial-id")) !== firstTrialId, { timeout: 60000 });
  await click(await editor().$("summary=试跑记录与对照"));
  await click(await button("读取最近试跑"));
  await editor().$("button*=最近第 1 次").waitForDisplayed();
  assert.equal(await editor().$("button*=最近第 1 次").isEnabled(), false);
  await click(await editor().$("button*=最近第 2 次"));
  assert.equal((await editor().$$("[data-prompt-trial-result]")).length, 2);
  const trialIds = await editor().$$("[data-prompt-trial-id]").map((item) => item.getAttribute("data-prompt-trial-id"));
  assert.equal(new Set(trialIds).size, 2);
  await snapshot("trial-comparison", await editor().$("[data-prompt-trial-result]"));
  checks.push("two real Mock trials display distinct record identities, prevent self-comparison and preserve their responses");

  await click(await button("区域编辑"));
  const retained = await values();
  await browser.execute(async () => {
    const { promptList, promptUpdate } = await import("/src/api/prompt.ts");
    const item = (await promptList()).find((row) => row.name === "canvas_text_transform");
    item.definition.regions[0].content += "\n并发编辑已保存。";
    await promptUpdate({ name: item.name, definition: item.definition, expected_version: item.version });
  });
  await click(await button("保存"));
  await browser.waitUntil(async () => (await browser.$("body").getText()).includes("其他会话"));
  assert.deepEqual(await values(), retained);
  await click(await browser.$('button[aria-label="刷新提示词"]'));
  await browser.$('[role="dialog"]').waitForDisplayed();
  await browser.keys("Escape");
  await browser.$('[role="dialog"]').waitForExist({ reverse: true });
  assert.deepEqual(await values(), retained);
  await click((await regions())[0].$("textarea")); await browser.keys("Tab");
  assert.equal(await browser.execute(() => document.activeElement?.matches(":focus-visible")), true);
  checks.push("concurrent saves reject overwrites, cancelled navigation preserves the draft and keyboard focus remains visible");

  await click(await browser.$('button[aria-label="刷新提示词"]'));
  await browser.$('[role="dialog"]').waitForDisplayed();
  const refreshed = await current();
  const refreshedGoal = refreshed.definition.regions.find((region) => region.content.includes("并发编辑已保存。"));
  assert(refreshedGoal);
  await click(await browser.$('[role="dialog"]').$("button=放弃草稿"));
  await browser.waitUntil(async () => (await values()).includes(refreshedGoal.content), { timeout: 20000 });
  await clean();
  const beforeReset = await current();
  await click(await button("恢复默认内容")); await browser.$('[role="dialog"]').waitForDisplayed();
  await click(await browser.$('[role="dialog"]').$("button=重置"));
  await browser.waitUntil(async () => (await current()).version !== beforeReset.version, { timeout: 20000 });
  await browser.waitUntil(async () => JSON.stringify(await values()) === JSON.stringify(original), { timeout: 20000 });
  await clean();
  assert.deepEqual(await values(), original);
  checks.push("reset restores the current default definition through the version-checked save path");

  const project = await browser.execute(async () => {
    const { createProject } = await import("/src/api/project.ts");
    return createProject({ title: "浏览器提示词范围", description: "", project_type: "novel_long" });
  });
  await browser.refresh(); await openPrompt();
  const scope = await browser.$('button[role="combobox"][aria-label="提示词配置范围"]');
  await click(scope);
  await browser.$('[role="listbox"]').waitForDisplayed();
  await click(await browser.$('[role="listbox"]').$(`span=${project.title}`));
  await editor().$("summary=项目配置版本").waitForDisplayed({ timeout: 20000 });
  await clean();
  await fill((await regions())[0].$("textarea"), original[0] + "\n项目独立规则。");
  await click(await button("保存")); await clean();
  assert((await values())[0].includes("项目独立规则"));
  assert(!(await current()).definition.regions.some((region) => region.content.includes("项目独立规则")));
  await click(await editor().$("summary=项目配置版本"));
  await click(await button("读取版本对照"));
  const historySelect = await editor().$('button[role="combobox"][aria-label="对照版本"]');
  await historySelect.waitForDisplayed();
  await click(historySelect); await browser.keys(["End", "Enter"]);
  await browser.$('[role="listbox"]').waitForExist({ reverse: true });
  await click(await button("载入为草稿"));
  await browser.waitUntil(async () => JSON.stringify(await values()) === JSON.stringify(original));
  assert.equal(await button("保存").isEnabled(), true);
  await click(await button("保存")); await clean();
  checks.push("a project configuration history snapshot restores into an editable draft and saves as a new version");
  await click(await button("使用全局配置")); await browser.$('[role="dialog"]').waitForDisplayed();
  await click(await browser.$('[role="dialog"]').$("button=重置"));
  await browser.waitUntil(async () => JSON.stringify(await values()) === JSON.stringify(original), { timeout: 20000 });
  await clean();
  assert.deepEqual(await values(), original);
  await click(await editor().$("summary=创作成果与历史结构"));
  await click(await button("导入成果"));
  const dialog = await browser.$('[role="dialog"]'); await dialog.waitForDisplayed();
  await fill(dialog.$("textarea"), "{invalid");
  await click(await dialog.$("button=保存为新版本"));
  await dialog.$('[role="alert"]').waitForDisplayed();
  assert.equal(await dialog.$("textarea").getValue(), "{invalid");
  const wrongProducer = JSON.stringify({ producer: "canvas_text_asset_draft", schema: { type: "object" }, data: {} });
  await fill(dialog.$("textarea"), wrongProducer);
  await click(await dialog.$("button=保存为新版本"));
  await browser.waitUntil(async () => (await dialog.$('[role="alert"]').getText()).includes("其他生成阶段"));
  assert.equal(await dialog.$("textarea").getValue(), wrongProducer);
  await snapshot("content-producer-mismatch", dialog);
  await fill(dialog.$("textarea"), JSON.stringify({ producer: "canvas_text_transform", schema: { type: "object", properties: {
    "人物": { type: "object", properties: { "选择": { type: "string", "x-a4n-field-id": "choice" } }, required: ["选择"] },
  }, required: ["人物"] }, data: { "人物": { "选择": "保留来信" } } }, null, 2));
  await click(await dialog.$("button=保存为新版本"));
  await browser.waitUntil(async () => (await dialog.getText()).includes("第 1 版"), { timeout: 20000 });
  await snapshot("content-history", dialog);
  const revisedDocument = JSON.parse(await dialog.$("textarea").getValue());
  const fields = revisedDocument.schema.properties["人物"];
  fields.properties["决定"] = fields.properties["选择"];
  delete fields.properties["选择"];
  fields.required = ["决定"];
  revisedDocument.data["人物"] = { "决定": "打开密封信" };
  await fill(dialog.$("textarea"), JSON.stringify(revisedDocument, null, 2));
  await click(await dialog.$("button=保存为新版本"));
  await browser.waitUntil(async () => (await dialog.getText()).includes("第 2 版"), { timeout: 20000 });
  await click(await dialog.$("button=导出成果"));
  await browser.waitUntil(async () => (await readdir(downloads)).some((file) => file.endsWith(".json")), { timeout: 20000 });
  const exportedFile = (await readdir(downloads)).find((file) => file.endsWith(".json"));
  const exported = JSON.parse(await readFile(`${downloads}/${exportedFile}`, "utf8"));
  assert.deepEqual(Object.keys(exported), ["producer", "schema", "data"]);
  assert.equal(exported.schema.properties["人物"].properties["决定"]["x-a4n-field-id"], "choice");
  assert.equal(exported.data["人物"]["决定"], "打开密封信");
  await browser.keys("Escape"); await dialog.waitForExist({ reverse: true });
  await click(await editor().$("button*=第 1 版")); await dialog.waitForDisplayed();
  assert.equal(JSON.parse(await dialog.$("textarea").getValue()).data["人物"]["选择"], "保留来信");
  await snapshot("content-restore-preview", dialog);
  await click(await dialog.$("button=将此版本恢复为新版本"));
  await browser.waitUntil(async () => (await dialog.getText()).includes("第 3 版"), { timeout: 20000 });
  assert.equal(JSON.parse(await dialog.$("textarea").getValue()).data["人物"]["选择"], "保留来信");
  await snapshot("content-restored", dialog);
  await browser.keys("Escape"); await dialog.waitForExist({ reverse: true });
  checks.push("creative documents recover invalid imports, preserve field IDs across renamed revisions, download portable JSON and restore history as a new revision");
  await browser.execute(async (projectId) => {
    const { contentDocumentList, contentDocumentGet, contentDocumentSave } = await import("/src/api/prompt.ts");
    const rows = await contentDocumentList({ project_id: projectId, producer: "canvas_text_transform", chapter_id: null, before_id: null });
    let record = await contentDocumentGet(projectId, rows[0].id);
    for (let revision = record.revision + 1; revision <= 27; revision++) {
      record = await contentDocumentSave({ project_id: projectId, document_id: record.id, expected_revision: record.revision,
        document: { producer: record.document.schema.producer, schema: record.document.schema.definition.schema, data: record.document.data } });
    }
  }, project.id);
  await click(await button("读取成果"));
  await button("读取更早成果").waitForDisplayed();
  await click(await editor().$("button*=第 27 版")); await dialog.waitForDisplayed();
  const pagedDocument = JSON.parse(await dialog.$("textarea").getValue());
  pagedDocument.data["人物"]["选择"] = "核对更早成果";
  await fill(dialog.$("textarea"), JSON.stringify(pagedDocument, null, 2));
  await click(await dialog.$("button=保存为新版本"));
  await browser.waitUntil(async () => (await dialog.getText()).includes("第 28 版"), { timeout: 20000 });
  await browser.keys("Escape"); await dialog.waitForExist({ reverse: true });
  await button("读取更早成果").waitForDisplayed();
  await snapshot("content-pagination", await button("读取更早成果"));
  await click(await button("读取更早成果"));
  await editor().$("button*=第 1 版").waitForDisplayed();
  await button("读取更早成果").waitForExist({ reverse: true });
  checks.push("saving a new document revision keeps the older-page action available and pagination reaches the oldest revision");
  const openOutputPrompt = async (name) => {
    const title = await browser.execute(async (name) => {
      const { promptList } = await import("/src/api/prompt.ts");
      return (await promptList()).find((prompt) => prompt.name === name).title;
    }, name);
    await browser.$('input[aria-label="按名称 / 标题 / 描述搜索"]').setValue(name);
    await click(await browser.$('[data-prompt-list]').$(`button*=${title}`));
    await editor().$(`h3=${title}`).waitForDisplayed();
    return editor().$("[data-prompt-output]");
  };
  const jsonOutput = await openOutputPrompt("blueprint_story_core");
  assert((await jsonOutput.getText()).includes("JSON 对象"));
  await click(await jsonOutput.$("summary=查看完整字段与约束"));
  const outputSchema = JSON.parse(await jsonOutput.$("[data-prompt-output-schema]").getValue());
  assert.equal(outputSchema.type, "object"); assert(outputSchema.required.includes("full_synopsis"));
  await snapshot("output-json-object", jsonOutput);
  const arrayOutput = await openOutputPrompt("character_conflict_check");
  assert((await arrayOutput.getText()).includes("JSON 数组"));
  await click(await arrayOutput.$("summary=查看完整字段与约束"));
  assert.equal(JSON.parse(await arrayOutput.$("[data-prompt-output-schema]").getValue()).type, "array");
  await snapshot("output-json-array-schema", arrayOutput);
  await click(await button("预览"));
  await fill(await editor().$("[data-prompt-preview-input]"), "检查资料中的角色矛盾");
  await click(await editor().$("[data-prompt-preview-run]"));
  await editor().$("[data-prompt-preview-result]").waitForDisplayed();
  const arrayRequest = JSON.parse(await editor().$("[data-prompt-preview-result]").getValue());
  assert(!("response_format" in arrayRequest));
  assert(arrayRequest.messages.some((message) => message.content.includes('[A4N_OUTPUT_CONTRACT]') && message.content.includes('"type":"array"')));
  await snapshot("output-json-array", await editor().$("[data-prompt-preview-result]"));
  const textOutput = await openOutputPrompt("canvas_text_transform");
  assert((await textOutput.getText()).includes("纯文本正文"));
  await snapshot("output-plain-text", textOutput);
  const agentOutput = await openOutputPrompt("agent_method");
  assert((await agentOutput.getText()).includes("原生工具模式"));
  assert(!(await agentOutput.getText()).includes("JSON 对象，按下列字段结构返回"));
  await click(await button("预览"));
  const protocol = await editor().$('select');
  await protocol.selectByAttribute("value", "native_tools");
  assert.equal(await editor().$("[data-prompt-preview-run]").isEnabled(), false);
  assert.equal(await editor().$("[data-prompt-trial-run]").isExisting(), false);
  await snapshot("output-agent-protocol", protocol);
  await protocol.selectByAttribute("value", "agent_json_compat");
  assert.equal(await editor().$("[data-prompt-trial-run]").isExisting(), true);
  await fill(await editor().$("[data-prompt-preview-variables]"), JSON.stringify({ profile_id: "general", delegated: false }));
  await fill(await editor().$("[data-prompt-preview-input]"), "核对当前目标");
  await click(await editor().$("[data-prompt-preview-run]"));
  await editor().$("[data-prompt-preview-result]").waitForDisplayed();
  const agentRequest = JSON.parse(await editor().$("[data-prompt-preview-result]").getValue());
  assert.equal(agentRequest.response_format.type, "json_object");
  assert(agentRequest.messages.some((message) => message.role === "user" && message.content === "核对当前目标"));
  checks.push("output formats and full schemas are visible for JSON objects, arrays and text; Agent preview uses explicit protocol selection and real history binding");
  await writeFile(`${output}/report.json`, JSON.stringify({ success: true, checks, screenshots }, null, 2));
} catch (error) {
  await writeFile(`${output}/report.json`, JSON.stringify({ success: false, error: String(error), checks, screenshots }, null, 2));
  if (browser) { await browser.saveScreenshot(`${output}/failure.png`); await writeFile(`${output}/failure.txt`, await browser.$("body").getText()); }
  throw error;
} finally {
  try { if (browser) await browser.deleteSession(); } finally {
    try { await stopProcess(server); } finally {
      if (browserTemporary) await rm(browserTemporary, { recursive: true, force: true });
    }
  }
}
