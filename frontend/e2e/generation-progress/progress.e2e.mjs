import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
const artifacts = new URL("../../../data/progress-browser/", import.meta.url);

describe("shared generation progress", () => {
  before(async () => {
    await mkdir(artifacts, { recursive: true });
    await browser.url("/e2e/generation-progress/");
    await $("button=文本").waitForDisplayed();
  });
  afterEach(async function () {
    if (this.currentTest?.state !== "failed") return;
    await mkdir(artifacts, { recursive: true });
    await browser.saveScreenshot(new URL("failure.png", artifacts).pathname);
    console.error(await browser.execute(() => ({ body: document.body.innerText, errors: window.progressFixture?.errors, location: location.href })));
    console.error(await browser.getLogs("browser"));
  });
  for (const width of [390, 1024, 1440]) {
    it(`uses one lifecycle for text, image and video at ${width}px`, async () => {
      await browser.setWindowSize(width, 900);
      for (const modality of ["文本", "图片", "视频"]) {
        await $(`button=${modality}`).click();
        await $('[role="dialog"]').waitForDisplayed();
        assert.equal((await $$('[role="dialog"]')).length, 1);
        assert.equal(await browser.execute(() => document.activeElement?.closest('[role="dialog"]') != null), true);
        await browser.keys("Escape");
        assert.equal(await $('[role="dialog"]').isDisplayed(), true);
        await browser.execute(() => window.progressFixture.emit("provider_stream", "首次生成的输出"));
        await browser.execute(() => window.progressFixture.emit("model_output_correction", "纠正后的输出"));
        await browser.waitUntil(async () => (await $('[role="dialog"]').getText()).includes("纠正模型输出"));
        assert.equal(await $('[role="progressbar"]').getAttribute("aria-valuenow"), "81");
        assert.equal(await browser.execute(() => document.documentElement.scrollWidth - document.documentElement.clientWidth), 0);
        await browser.waitUntil(async () => Math.abs(await browser.execute(() => {
          const track = document.querySelector('[role="progressbar"]');
          return track.firstElementChild.getBoundingClientRect().width / track.getBoundingClientRect().width;
        }) - 0.81) < 0.02);
        if (modality === "文本") await browser.saveScreenshot(new URL(`correction-${width}.png`, artifacts).pathname);
        await browser.execute(() => window.progressFixture.finish());
        await $("button=关闭").waitForDisplayed();
        assert.equal(await $('[role="progressbar"]').getAttribute("aria-valuenow"), "100");
        await browser.keys("Escape");
        await $('[role="dialog"]').waitForDisplayed({ reverse: true });
        assert.equal(await browser.execute(() => document.activeElement?.textContent), modality);
      }
    });
  }

  it("exposes cancellation and failures immediately, including with a text backlog", async () => {
    await $("button=视频").click();
    await $('[role="dialog"]').waitForDisplayed();
    await $("button=停止生成").click();
    await $("button=关闭").waitForDisplayed();
    assert.match(await $('[role="dialog"]').getText(), /取消|停止/);
    await $("button=关闭").click();
    await $("button=文本").click();
    await browser.execute(() => {
      window.progressFixture.emit("provider_stream", "输出".repeat(20_000));
      window.progressFixture.finish("上游读取超时");
    });
    await $("button=关闭").waitForDisplayed();
    assert.match(await $('[role="dialog"]').getText(), /上游读取超时/);
    await mkdir(artifacts, { recursive: true });
    await browser.saveScreenshot(new URL("error.png", artifacts).pathname);
    assert.deepEqual(await browser.execute(() => window.progressFixture.errors), []);
  });
});
