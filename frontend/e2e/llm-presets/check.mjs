import assert from "node:assert/strict";
import { mkdir, writeFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { remote } from "webdriverio";
import { startVite, stopProcess } from "../process.mjs";

const output = process.env.A4N_PROVIDER_SETTINGS_OUTPUT ?? fileURLToPath(new URL("../../../data/provider-settings-browser/", import.meta.url));
const port = process.env.VITE_PORT ?? "4197";
const vite = await startVite(port, "/e2e/llm-presets/", { VITE_A4N_API_TRANSPORT: "tauri", VITE_A4N_API_BASE_URL: "http://127.0.0.1:19997/api", A4N_WEB_ADDR: "127.0.0.1:19997", A4N_DISABLE_VITE_HMR: "1" });
let browser;
const checks = [];
try {
  await mkdir(output, { recursive: true });
  browser = await remote({ logLevel: "error", capabilities: { browserName: "chrome", "wdio:chromedriverOptions": { binary: process.env.A4N_WDIO_CHROMEDRIVER_BINARY ?? "/usr/bin/chromedriver" }, "goog:chromeOptions": { binary: process.env.A4N_WDIO_CHROMIUM_BINARY ?? "/usr/bin/chromium", args: ["--headless=new", "--no-sandbox", "--disable-dev-shm-usage"] } } });
  const waitText = async (text) => browser.waitUntil(async () => (await browser.$("body").getText()).includes(text));
  const click = async (text, selector = "body") => (await (await browser.$$(selector)).at(-1).$(`button=${text}`)).click();
  const field = async (text) => browser.$(`//div[@role='dialog']//label[span[contains(., '${text}')]]//input`);
  const setField = async (text, value) => (await field(text)).setValue(value);
  const choose = async (text, value) => { await browser.$(`//div[@role='dialog']//label[span[contains(., '${text}')]]//button[@role='combobox']`).click(); await browser.$(`[role="option"]=${value}`).click(); };
  const closed = () => browser.waitUntil(async () => (await browser.$$('[role="dialog"]')).length === 0);
  const wheel = async (region, deltaY) => {
    const point = await region.execute((element) => { const box = element.getBoundingClientRect(); return { x: Math.round(box.left + box.width / 2), y: Math.round((Math.max(0, box.top) + Math.min(innerHeight, box.bottom)) / 2) }; });
    await browser.performActions([{ type: "wheel", id: "provider-wheel", actions: [{ type: "scroll", origin: "viewport", ...point, deltaX: 0, deltaY, duration: 200 }] }]);
    await browser.releaseActions();
  };
  const reached = async (element) => element.execute((node) => { const box = node.getBoundingClientRect(); const hit = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2); return Boolean(hit && node.contains(hit)); });
  const swipe = async (region) => {
    const touch = await region.execute((node) => { const box = node.getBoundingClientRect(); const top = Math.max(0, box.top), bottom = Math.min(innerHeight, box.bottom); return { x: Math.round(box.left + box.width / 2), y: Math.round(top + (bottom - top) * .75) }; });
    await browser.performActions([{ type: "pointer", id: "provider-touch", parameters: { pointerType: "touch" }, actions: [
      { type: "pointerMove", duration: 0, ...touch }, { type: "pointerDown", button: 0 }, { type: "pause", duration: 80 },
      { type: "pointerMove", duration: 250, x: touch.x, y: touch.y - 160 }, { type: "pointerUp", button: 0 },
    ] }]);
    await browser.releaseActions();
    await browser.waitUntil(async () => (await region.getProperty("scrollTop")) > 0, { timeout: 2500, timeoutMsg: "触屏滑动未移动列表" });
  };
  const templateRow = (title = "系统默认模板") => browser.$(`//span[normalize-space(.)='${title}']/ancestor::div[div/button][1]`);
  await browser.setWindowSize(1024, 900);
  await browser.url(`http://127.0.0.1:${port}/e2e/llm-presets/`); await waitText("写作模型");
  await click("视频"); await click("添加模型"); await choose("接入服务", "Seedance JSON");
  await setField("名称", "Wan 3.0 网关"); await setField("模型 ID", "wan3.0-video");
  const maximum = await field("最长时长");
  assert.equal(await maximum.getAttribute("min"), "1");
  assert.equal(await maximum.getAttribute("max"), "60");
  await maximum.setValue("61"); await click("保存", '[role="dialog"]');
  assert.equal(await maximum.execute((input) => input.validity.rangeOverflow), true);
  assert.equal(await browser.execute(() => window.__PROVIDER_ACCESS_E2E__.calls.some(({ command }) => command === "add_video_config")), false);
  await maximum.setValue("30"); await click("保存", '[role="dialog"]'); await closed();
  assert.equal(await browser.execute(() => window.__PROVIDER_ACCESS_E2E__.models.video.at(-1).max_duration_secs), 30);
  await (await browser.$$("button=编辑")).at(-1).click();
  assert.equal(await (await field("最长时长")).getValue(), "30");
  for (const width of [1440, 1024, 390]) {
    await browser.setWindowSize(width, 900);
    assert.equal(await browser.execute(() => document.documentElement.scrollWidth - document.documentElement.clientWidth), 0);
    await browser.saveScreenshot(`${output}/video-duration-${width}.png`);
    await (await field("最长时长")).scrollIntoView({ block: "center" });
    await browser.saveScreenshot(`${output}/video-duration-field-${width}.png`);
  }
  await click("保存", '[role="dialog"]'); await closed();
  assert.equal(await browser.execute(() => window.__PROVIDER_ACCESS_E2E__.calls.findLast(({ command }) => command === "update_video_config").args.input.config.max_duration_secs), 30);
  await browser.execute(() => { window.__PROVIDER_ACCESS_E2E__.catalog.providers[0].services.find(({ id }) => id === "service-5").limits.max_duration_secs = 15; });
  await click("重新读取"); await (await browser.$$("button=编辑")).at(-1).click();
  assert.equal(await (await field("最长时长")).getAttribute("max"), "15");
  const countBeforeRejectedSave = await browser.execute(() => window.__PROVIDER_ACCESS_E2E__.calls.filter(({ command }) => command === "update_video_config").length);
  await click("保存", '[role="dialog"]');
  assert.equal(await browser.execute(() => window.__PROVIDER_ACCESS_E2E__.calls.filter(({ command }) => command === "update_video_config").length), countBeforeRejectedSave);
  await (await field("最长时长")).setValue("15"); await click("保存", '[role="dialog"]'); await closed();
  checks.push("video_duration_30_seconds_save_edit_and_service_protocol_bounds");
  for (const [kind, label, serviceId] of [["llm", "文本", "service-0"], ["image", "图片", "service-2"], ["video", "视频", "service-3"]]) {
    await browser.setWindowSize(1440, 900);
    await browser.url(`http://127.0.0.1:${port}/e2e/llm-presets/`);
    await waitText("写作模型");
    if (kind === "llm") {
      await browser.execute(() => document.documentElement.classList.add("dark"));
      const personal = await browser.$("//span[normalize-space(.)='写作模型']/ancestor::div[div/button][1]");
      assert((await personal.getText()).includes("默认"));
      assert(!(await personal.getText()).includes("不可用，请检查服务与连接"));
      assert.equal(await personal.$("button=预览测试请求").isEnabled(), true);
    }
    if (kind !== "llm") {
      await browser.execute((modality, service) => {
        const state = window.__PROVIDER_ACCESS_E2E__;
        state.models[modality] = [{ id: -1, name: "系统默认模板", model: `${modality}-model`, binding: { provider_id: "example", service_id: service, connection_id: null, scope: "personal" }, is_default: false, available: false, has_api_key: false }];
      }, kind, serviceId);
      await click("重新读取"); await click(label);
    }
    const row = await templateRow();
    assert((await row.getText()).includes("未绑定个人连接"), `${label}模板应提示尚未绑定，不能误报服务故障`);
    assert(!(await row.getText()).includes("不可用，请检查服务与连接"));
    if (kind !== "video") assert.equal(await row.$("button=预览测试请求").isEnabled(), false);
    for (const width of [1440, 1024, 390]) {
      await browser.setWindowSize(width, 900);
      assert.equal(await browser.execute(() => document.documentElement.scrollWidth - document.documentElement.clientWidth), 0);
      await browser.saveScreenshot(`${output}/template-unbound-${kind}-${width}.png`);
    }
    await click("绑定连接并使用");
    await browser.keys("Escape"); await closed();
    assert.equal(await browser.execute(() => window.__PROVIDER_ACCESS_E2E__.calls.filter(({ command }) => command === "select_system_model").length), 0, "取消绑定不得更改默认模型");
    await click("绑定连接并使用"); await click("保存", '[role="dialog"]'); await closed();
    await browser.waitUntil(async () => !(await (await templateRow()).getText()).includes("未绑定个人连接"));
    const binding = await browser.execute(() => window.__PROVIDER_ACCESS_E2E__.calls.findLast(({ command }) => command === "select_system_model").args.input);
    assert.deepEqual(binding, { modality: kind, connection_id: 1 });
    assert.equal(await browser.execute((modality) => window.__PROVIDER_ACCESS_E2E__.models[modality].find((model) => model.id === -1).is_default, kind), true);
    if (kind !== "video") assert.equal(await (await templateRow()).$("button=预览测试请求").isEnabled(), true);
    checks.push(`unbound_template_status_and_binding_${kind}`);
  }
  for (const fault of ["provider", "service", "connection"]) {
    await browser.url(`http://127.0.0.1:${port}/e2e/llm-presets/`); await waitText("写作模型");
    await browser.execute((failure) => {
      const state = window.__PROVIDER_ACCESS_E2E__, template = state.models.llm.find((model) => model.id === -1);
      if (failure === "provider") state.catalog.providers[0].enabled = false;
      if (failure === "service") state.catalog.providers[0].services[0].enabled = false;
      if (failure === "connection") { template.binding.connection_id = 1; state.connections[0].has_api_key = false; }
      state.models.llm[0].available = false;
    }, fault);
    await click("重新读取");
    const row = await templateRow();
    assert((await row.getText()).includes("不可用，请检查服务与连接"), `${fault} 故障必须保留不可用提示`);
    assert(!(await row.getText()).includes("未绑定个人连接"));
    await browser.saveScreenshot(`${output}/template-unavailable-${fault}.png`);
    checks.push(`template_unavailable_${fault}`);
  }
  await browser.url(`http://127.0.0.1:${port}/e2e/llm-presets/?locale=en-US`); await waitText("System default template");
  assert((await (await templateRow("System default template")).getText()).includes("Personal connection not bound"));
  await browser.saveScreenshot(`${output}/template-unbound-en-390.png`);
  checks.push("template_unbound_english");
  for (const width of [1440, 1024, 800, 390]) {
    await browser.setWindowSize(width, 640);
    await browser.url(`http://127.0.0.1:${port}/e2e/llm-presets/?overflow=1`);
    await waitText("写作模型");
    if (width === 1440) await browser.execute(() => document.documentElement.classList.add("dark"));
    const providerNav = await browser.$('nav[aria-label="模型厂家"]');
    const lastProvider = await providerNav.$("button=滚动测试厂家 24");
    const lastModel = await browser.$('article[aria-label="备用模型"]');
    const region = await browser.$(width >= 1024 ? 'nav[aria-label="模型厂家"] + section' : width >= 768 ? ".a4n-settings-content > div > div" : ".a4n-settings-content");
    if (width >= 1024) {
      await wheel(providerNav, 100000);
      await browser.waitUntil(() => reached(lastProvider), { timeout: 2500, timeoutMsg: "厂家列表无法通过滚轮滚到底部" });
      assert.equal(await region.getProperty("scrollTop"), 0, "厂家滚动不应移动模型区域");
      await wheel(providerNav, -100000);
      await browser.waitUntil(async () => (await providerNav.getProperty("scrollTop")) === 0);
      await swipe(providerNav);
    } else await swipe(region);
    const navOffset = await providerNav.getProperty("scrollTop");
    await wheel(region, 100000);
    await browser.waitUntil(() => reached(lastModel), { timeout: 2500, timeoutMsg: `模型列表底部在 ${width}px 不可达` });
    if (width >= 1024) assert.equal(await providerNav.getProperty("scrollTop"), navOffset, "模型滚动不应移动厂家区域");
    assert.equal(await browser.execute(() => document.documentElement.scrollWidth - document.documentElement.clientWidth), 0);
    await browser.saveScreenshot(`${output}/scroll-${width}.png`);
    await wheel(width >= 1024 ? providerNav : region, -100000);
    await providerNav.$("button=示例厂家").click();
    for (let index = 1; index < 26; index++) await browser.keys("Tab");
    assert.equal(await browser.execute(() => document.activeElement.textContent), "滚动测试厂家 24");
    assert(await reached(lastProvider), "键盘焦点应将末尾厂家滚入可见区域");
    await browser.keys("Enter");
    await browser.waitUntil(async () => await lastProvider.getAttribute("aria-current") === "true");
    await browser.saveScreenshot(`${output}/providers-end-${width}.png`);
    checks.push(`long_provider_and_model_lists_are_reachable_${width}`);
  }
  await browser.url(`http://127.0.0.1:${port}/e2e/llm-presets/`);
  await waitText("写作模型");
  await browser.execute(() => { window.__PROVIDER_ACCESS_E2E__.catalog.providers[0].services[0].enabled = false; });
  await click("重新读取");
  await browser.waitUntil(async () => await browser.$("button=添加模型").isExisting());
  await click("添加模型");
  await setField("名称", "启用服务的新模型"); await setField("模型 ID", "responses-model");
  await click("保存", '[role="dialog"]'); await closed(); await waitText("启用服务的新模型");
  assert.equal(await browser.execute(() => window.__PROVIDER_ACCESS_E2E__.models.llm.at(-1).binding.service_id), "service-1");
  await browser.saveScreenshot(`${output}/disabled-presets-390.png`);
  checks.push("disabled_presets_keep_enabled_service_model_creation_available");
  await browser.url(`http://127.0.0.1:${port}/e2e/llm-presets/`);
  await waitText("写作模型");
  await browser.execute(() => { window.__PROVIDER_ACCESS_E2E__.models.llm[0].model = "proxy-writing"; });
  await click("重新读取"); await waitText("proxy-writing");
  assert.equal(await browser.$('article[aria-label="写作模型预设"]').isExisting(), false, "中转别名不应产生重复的未配置型号");
  assert.equal(await browser.$("button=管理厂家").isExisting(), false);
  await (await browser.$$("button=编辑")).at(-1).click();
  assert.equal(await (await field("上下文上限")).getValue(), "262144");
  assert.equal(await (await field("输出上限")).getValue(), "8192");
  assert.equal(await (await field("模型 ID")).getValue(), "proxy-writing");
  await click("保存", '[role="dialog"]'); await closed();
  assert.deepEqual(await browser.execute(() => window.__PROVIDER_ACCESS_E2E__.models.llm[0].extra_body_json), { seed: 4 });
  assert.equal(await browser.execute(() => window.__PROVIDER_ACCESS_E2E__.models.llm[0].model), "proxy-writing");
  checks.push("editing_existing_model_preserves_custom_parameters");
  assert.equal(await browser.$("button=添加模型").isExisting(), false);
  await browser.$('article[aria-label="另一个预设"] button').click();
  await choose("模型预设", "另一个预设 · second-model");
  assert.equal(await (await field("模型 ID")).getValue(), "second-model");
  assert.equal(await (await field("上下文上限")).getValue(), "131072");
  assert.equal(await (await field("输出上限")).getValue(), "16384");
  await setField("名称", "从预设建立的模型");
  await browser.saveScreenshot(`${output}/preset-selection.png`);
  await click("保存", '[role="dialog"]'); await closed();
  const presetModel = await browser.execute(() => window.__PROVIDER_ACCESS_E2E__.models.llm.at(-1));
  assert.equal(presetModel.binding.connection_id, 1);
  assert.deepEqual(presetModel.extra_body_json, { seed: 7 });
  checks.push("preset_selection_applies_parameters_and_keeps_connection");
  for (const width of [1440, 1024, 390]) { await browser.setWindowSize(width, 1100); assert.equal(await browser.execute(() => document.documentElement.scrollWidth - document.documentElement.clientWidth), 0); await browser.saveScreenshot(`${output}/default-${width}.png`); }
  await click("添加连接"); await setField("名称", "测试连接草稿"); await setField("接口地址", "https://new.example.invalid/v1"); await setField("API Key", "synthetic-new-key");
  await browser.execute(() => { window.__PROVIDER_ACCESS_E2E__.failSave = true; }); await click("保存", '[role="dialog"]'); await waitText("测试：版本已变化");
  assert.equal(await (await field("名称")).getValue(), "测试连接草稿"); await browser.saveScreenshot(`${output}/connection-error-390.png`);
  await browser.execute(() => { window.__PROVIDER_ACCESS_E2E__.failSave = false; }); await click("保存", '[role="dialog"]'); await closed();
  await waitText("https://new.example.invalid/v1");
  await click("编辑"); await setField("名称", "保留的本机草稿");
  await browser.execute(() => { const connection = window.__PROVIDER_ACCESS_E2E__.connections.at(-1); connection.revision += 1; connection.base_url = "https://latest.example.invalid/v1"; });
  await click("保存", '[role="dialog"]'); await waitText("测试：版本已变化"); await click("重新读取", '[role="dialog"]'); await waitText("已读取最新配置并保留草稿");
  assert.equal(await (await field("名称")).getValue(), "保留的本机草稿"); assert.equal(await (await field("接口地址")).getValue(), "https://latest.example.invalid/v1");
  await browser.saveScreenshot(`${output}/conflict-recovery-390.png`); await click("保存", '[role="dialog"]'); await closed(); checks.push("optimistic_conflict_rebase_preserves_draft");
  for (const [action, key] of [["替换密钥", "synthetic-replacement"], ["清除密钥", null], ["保留已保存密钥", null]]) {
    await click("编辑"); await choose("密钥操作", action); if (key) await setField("API Key", key); await click("保存", '[role="dialog"]'); await closed();
  }
  await waitText("未设置密钥"); checks.push("connection_create_error_draft_replace_clear_keep");
  for (const [kind, name] of [["文本", "文本"], ["图片", "图片"], ["视频", "视频"], ["Embedding", "向量"]]) {
    await click(kind);
    if (kind === "文本") await browser.$('article[aria-label="工作模型"] button').click(); else await click("添加模型");
    await setField("名称", `新增${name}模型`); await setField("模型 ID", `${name}-model`);
    if (kind === "图片") { await click("读取模型列表", '[role="dialog"]'); await browser.waitUntil(async () => (await browser.$$("datalist option")).length === 1); }
    await click("保存", '[role="dialog"]'); await closed(); await waitText(`新增${name}模型`);
    assert.equal(await browser.execute((modality) => window.__PROVIDER_ACCESS_E2E__.models[modality].at(-1).binding.connection_id, { "文本": "llm", "图片": "image", "视频": "video", "Embedding": "embedding" }[kind]), 2);
  }
  checks.push("all_modalities_create_and_discovery");
  await click("文本"); await click("绑定连接并使用"); await click("保存", '[role="dialog"]'); await closed();
  await browser.$('article[aria-label="备用模型"] button').click(); await browser.keys("Escape"); await closed(); checks.push("template_binding_and_escape");
  await browser.url(`http://127.0.0.1:${port}/e2e/llm-presets/?scope=system`); await waitText("管理厂家"); await click("管理厂家"); await click("添加厂家", '[role="dialog"]');
  await setField("厂家 ID", "new-provider"); await setField("名称", "新厂家"); await browser.saveScreenshot(`${output}/provider-editor-390.png`); await click("保存", '[role="dialog"]'); await waitText("新厂家");
  await browser.saveScreenshot(`${output}/directory-390.png`); checks.push("admin_provider_create_same_adapter");
  const calls = await browser.execute(() => window.__PROVIDER_ACCESS_E2E__.calls.map(({ command }) => command));
  await writeFile(`${output}/report.json`, JSON.stringify({ success: true, checks, calls }, null, 2));
  console.log(`Provider settings browser passed ${checks.length} workflows at 1440/1024/800/390px.`);
} catch (error) {
  if (browser) { await browser.saveScreenshot(`${output}/failure.png`); await writeFile(`${output}/failure.txt`, await browser.$("body").getText()); }
  throw error;
} finally { if (browser) await browser.deleteSession(); await stopProcess(vite); }
