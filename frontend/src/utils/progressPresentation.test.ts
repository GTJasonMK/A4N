import { describe, expect, it } from "vitest";

import type { ProgressMeta, ProgressTimelineItem } from "../api/progress";
import { translateMessage, type Locale, type MessageTranslator } from "../i18n";
import { streamLineFromBuffer } from "./progressDisplay";
import { compactProgressEvents, progressDisplayModel } from "./progressPresentation";

const translator = (locale: Locale): MessageTranslator =>
  (key, params) => translateMessage(locale, key, params);

const meta: ProgressMeta = {
  taskKind: "llm_call",
  stageCode: "llm_call",
  stageLabel: "模型生成",
  phaseKind: "model_stream",
  detail: "模型已开始输出片段规划",
  unitLabel: "片段",
  itemIndex: 1,
  itemTotal: 5,
  parentStageCode: null,
  severity: "info",
  estimated: false,
  persistent: false,
};

describe("progress presentation", () => {
  it("uses the same correction stage for every modality", () => {
    for (const taskKind of ["llm_call", "manga_generation", "video_generation", "image_generation"]) {
      const display = progressDisplayModel({
        current: 81, total: 100, message: "等待纠正结果", locale: "zh-CN", t: translator("zh-CN"),
        meta: { ...meta, taskKind, stageCode: "model_output_correction", phaseKind: "validate" },
      });
      expect(display.stage).toBe("纠正模型输出");
      expect(display.etaMode).toBe("hidden");
      expect(display.percent).toBe(81);
    }
  });
  it("compacts cumulative model output to the latest single-line tail", () => {
    expect(streamLineFromBuffer(`  start\n${"尾".repeat(200)}  `)).toBe(
      `…${"尾".repeat(180)}`,
    );
  });

  it("uses structured metadata for the rich progress display", () => {
    expect(
      progressDisplayModel({
        current: 40,
        total: 100,
        message: "fallback",
        meta,
        locale: "zh-CN",
        t: translator("zh-CN"),
      }),
    ).toMatchObject({
      stage: "语言模型调用",
      detail: "模型已开始输出片段规划",
      countLabel: "第 2/5 项",
      etaMode: "hidden",
    });
  });

  it("uses the explicit stage instead of guessing one from message text", () => {
    expect(
      progressDisplayModel({
        current: 1,
        total: 2,
        message: "正在保存生成结果",
        fallbackStage: "后台任务",
        locale: "zh-CN",
        t: translator("zh-CN"),
      }),
    ).toMatchObject({
      stage: "后台任务",
      detail: "正在保存生成结果",
    });
  });

  it("localizes structured stages instead of rendering backend Chinese", () => {
    const display = progressDisplayModel({
      current: 1,
      total: 2,
      message: "正在连接模型",
      meta: { ...meta, stageCode: "provider_connect", phaseKind: "model_connect" },
      locale: "en-US",
      t: translator("en-US"),
    });

    expect(display).toMatchObject({
      stage: "Connecting to model",
      detail: "Connecting to the model",
      countLabel: "2/5",
    });
    expect(display.stage).not.toContain("模型");
    expect(display.detail).not.toContain("正在");
  });

  it("labels Manga pipeline stages and page progress precisely", () => {
    const mangaMeta: ProgressMeta = {
      ...meta,
      taskKind: "manga_generation",
      stageCode: "manga_storyboard",
      phaseKind: "structured_output",
      detail: null,
      unitLabel: "页",
      itemIndex: 0,
      itemTotal: 5,
    };
    const display = progressDisplayModel({
      current: 12,
      total: 32,
      message: "第 1/5 页：页面分镜已保存",
      meta: mangaMeta,
      locale: "zh-CN",
      t: translator("zh-CN"),
    });

    expect(display).toMatchObject({
      stage: "单页分镜",
      countLabel: "第 1/5 项",
    });

    const english = progressDisplayModel({
      current: 12,
      total: 32,
      message: "Page 1/5: storyboard saved",
      meta: {
        ...mangaMeta,
        stageCode: "manga_image_progress",
        phaseKind: "asset_generation",
        unitLabel: "page",
      },
      locale: "en-US",
      t: translator("en-US"),
    });
    expect(english).toMatchObject({
      stage: "Full-page image",
      countLabel: "1/5",
      etaMode: "hidden",
    });
  });

  it("keeps distinct backend stages while compacting duplicate snapshots", () => {
    const event = (id: string, detail: string): ProgressTimelineItem => ({
      id,
      status: "running",
      current: 40,
      total: 100,
      message: detail,
      meta: { ...meta, detail },
      timestamp: 1,
    });

    expect(
      compactProgressEvents(
        [event("1", "连接模型"), event("2", "连接模型"), event("3", "模型输出")],
        12,
      ),
    ).toHaveLength(2);
  });
});
