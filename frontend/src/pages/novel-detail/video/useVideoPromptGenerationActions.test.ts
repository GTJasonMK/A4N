import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ChapterRow } from "../shared";
import type { ChapterVideoPrompt, VideoSegmentExecutionRecipe } from "../../../api/video";
import type { LoadedSegmentPlanDraft } from "./loadVideoTabData";
import { translateMessage, type MessageTranslator } from "../../../i18n";
import { DEFAULT_VIDEO_OPTIONS } from "./videoTabConstants";
import { videoDurationLimitsFromConfig } from "./videoOptionUtils";
import { videoSegmentRecipeFrameFingerprintJson } from "./videoSegmentPlan";
import { sha256Hex } from "../../../utils/contentHash";

const mocks = vi.hoisted(() => ({
  startChapterVideoFramePrompts: vi.fn(),
  startChapterVideoPrompts: vi.fn(),
  startChapterVideoSegmentPlan: vi.fn(),
  runGenerationProgressTaskThen: vi.fn(),
  confirmDialog: vi.fn(),
}));

const t: MessageTranslator = (key, params) => translateMessage("zh-CN", key, params);

vi.mock("../../../api/video", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../../api/video")>()),
  startChapterVideoFramePrompts: mocks.startChapterVideoFramePrompts,
  startChapterVideoPrompts: mocks.startChapterVideoPrompts,
  startChapterVideoSegmentPlan: mocks.startChapterVideoSegmentPlan,
}));

vi.mock("../../../api/image", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../../api/image")>()),
  startImageGeneration: vi.fn(),
  uploadImage: vi.fn(),
  verifyImageGenerationResult: vi.fn(),
}));

vi.mock("../../../api/generationTasks", () => ({
  generationClient: {
    cancel: vi.fn(),
    waitForTerminal: vi.fn(),
  },
}));

vi.mock("../../../components/feedback/ConfirmDialog", () => ({
  confirmDialog: mocks.confirmDialog,
}));

vi.mock("../../../hooks/runGenerationProgressTask", () => ({
  runGenerationProgressTaskThen: mocks.runGenerationProgressTaskThen,
}));

import { useVideoPromptGenerationActions } from "./useVideoPromptGenerationActions";

describe("video segment-plan generation actions", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.startChapterVideoSegmentPlan.mockResolvedValue({
      event_schema_version: 1,
      task_id: "resume-task",
      attempt: 1,
      status: "running",
    });
    mocks.startChapterVideoFramePrompts.mockResolvedValue({
      event_schema_version: 1,
      task_id: "frame-task",
      attempt: 1,
      status: "running",
    });
    mocks.startChapterVideoPrompts.mockResolvedValue({
      event_schema_version: 1,
      task_id: "video-prompt-task",
      attempt: 1,
      status: "running",
    });
    mocks.runGenerationProgressTaskThen.mockImplementation(
      async (_runProgressTask, _handle, _options, afterTerminal, onUpdate) => {
        onUpdate?.({
          latestCheckpoint: { checkpoint_key: "video_segment_plan.shot.shot-2" },
          streams: { segment_plan_draft: { text: "" } },
        });
        return afterTerminal({});
      },
    );
  });

  it("continues with the persisted workflow options instead of the current form", async () => {
    const resumeOptions: LoadedSegmentPlanDraft["resumeOptions"] = {
      workflow_mode: "shared_segment_plan",
      style: "首次运行风格",
      prompt_output_language: "en",
      prompt_batch_size: 1,
      duration_secs: 10,
      duration_secs_options: [6, 10],
      aspect_ratio: "9:16",
      reference_image_ids: [],
      video_library_image_ids: [],
      regenerate_existing: false,
      target_narrative_unit_index: 2,
    };
    const segmentPlanDraft: LoadedSegmentPlanDraft = {
      workflowRunId: 8,
      workflowStatus: "cancelled",
      resumeTaskId: "segment-task-8",
      resumeOptions,
      workflowProgress: {
        current: 87,
        total: 100,
        message: "已完成镜头 1",
        percent: 87,
        meta: null,
        updated_at: "2026-07-29T00:00:00Z",
      },
      segments: [{ segment_number: 1 }],
      recipes: new Map(),
      completedShotCount: 1,
      totalShotCount: 3,
    };
    const addToast = vi.fn();
    const refreshPrompts = vi.fn().mockResolvedValue(undefined);
    const refreshSegmentPlanDraft = vi.fn().mockResolvedValue(segmentPlanDraft);
    const actions = useVideoPromptGenerationActions({
      projectId: 19,
      chapter: { id: 3 } as ChapterRow,
      options: DEFAULT_VIDEO_OPTIONS,
      segmentPlanOptions: null,
      durationLimits: videoDurationLimitsFromConfig(null),
      promptInputSelectionError: "当前表单无效",
      referenceIds: [],
      videoLibraryImageIds: [],
      frameImages: [],
      segmentPlanPrompt: null,
      segmentPlanDraft,
      framePrompts: [],
      allFramePrompts: [],
      allFinalVideoPrompts: [],
      setImages: vi.fn(),
      currentContentHash: null,
      actionScopeKey: "19:3",
      locale: "zh-CN",
      t,
      addToast,
      runProgressTask: vi.fn(),
      loadAll: vi.fn().mockResolvedValue(undefined),
      refreshPrompts,
      refreshSegmentPlanDraft,
      setSegmentPlanPreview: vi.fn(),
      beginAction: vi.fn().mockReturnValue(true),
      isCurrentActionScope: vi.fn().mockReturnValue(true),
      finishAction: vi.fn(),
    });

    await actions.handleGenerateSegmentPlan();

    expect(mocks.startChapterVideoSegmentPlan).toHaveBeenCalledWith(
      19,
      3,
      resumeOptions,
      "segment-task-8",
    );
    expect(mocks.runGenerationProgressTaskThen.mock.calls[0]?.[2]).toMatchObject({
      startMessage: expect.stringContaining("已加载持久化进度 87%"),
    });
    expect(refreshSegmentPlanDraft).toHaveBeenCalledOnce();
    expect(addToast).not.toHaveBeenCalledWith(expect.stringContaining("请填写"), "error");
  });

  it("supports fresh planning followed by boundary, first-frame, storyboard, and Chat chains", async () => {
    const commonParams: Parameters<typeof useVideoPromptGenerationActions>[0] = {
      projectId: 19,
      chapter: { id: 3 } as ChapterRow,
      options: DEFAULT_VIDEO_OPTIONS,
      segmentPlanOptions: DEFAULT_VIDEO_OPTIONS,
      durationLimits: videoDurationLimitsFromConfig(null),
      promptInputSelectionError: null,
      referenceIds: [],
      videoLibraryImageIds: [],
      frameImages: [],
      segmentPlanPrompt: null,
      segmentPlanDraft: null,
      framePrompts: [],
      allFramePrompts: [],
      allFinalVideoPrompts: [],
      setImages: vi.fn(),
      currentContentHash: null,
      actionScopeKey: "19:3",
      locale: "zh-CN",
      t,
      addToast: vi.fn(),
      runProgressTask: vi.fn(),
      loadAll: vi.fn().mockResolvedValue(undefined),
      refreshPrompts: vi.fn().mockResolvedValue(undefined),
      refreshSegmentPlanDraft: vi.fn().mockResolvedValue(null),
      setSegmentPlanPreview: vi.fn(),
      beginAction: vi.fn().mockReturnValue(true),
      isCurrentActionScope: vi.fn().mockReturnValue(true),
      finishAction: vi.fn(),
    };

    await useVideoPromptGenerationActions(commonParams).handleGenerateSegmentPlan();

    expect(mocks.startChapterVideoSegmentPlan).toHaveBeenCalledWith(
      19,
      3,
      expect.objectContaining({
        workflow_mode: "shared_segment_plan",
        reference_image_ids: [],
        video_library_image_ids: [],
      }),
      undefined,
    );

    const recipe = (
      segmentNumber: number,
      workflowMode: VideoSegmentExecutionRecipe["workflow_mode"],
    ): VideoSegmentExecutionRecipe => ({
      schema_version: "video_segment_execution_recipe_v1",
      segment_number: segmentNumber,
      workflow_mode: workflowMode,
      style: `片段 ${segmentNumber} 风格`,
      prompt_output_language: "zh_cn",
      duration_secs: 6,
      duration_secs_options: [6],
      aspect_ratio: "16:9",
      reference_image_ids: [100 + segmentNumber],
      video_library_image_ids: [200 + segmentNumber],
      guidance_mode: workflowMode === "chat_video" ? "none" : "system_frames",
      guidance_reference_image_ids: [],
      continuity_source_video_id: null,
      reference_media: null,
      adopted_video_id: null,
    });
    const chains = [
      { recipe: recipe(2, "boundary_frames"), frameBatchSize: 1 },
      { recipe: recipe(1, "first_frame_chain"), frameBatchSize: 1 },
      { recipe: recipe(2, "first_frame_chain"), frameBatchSize: 1 },
      { recipe: recipe(3, "storyboard"), frameBatchSize: 1 },
      { recipe: recipe(4, "chat_video"), frameBatchSize: null },
    ];
    const actions = useVideoPromptGenerationActions({
      ...commonParams,
      segmentPlanPrompt: { id: 44 } as ChapterVideoPrompt,
    });

    for (const chain of chains) {
      const targetSegment = {
        source_shot_id: `shot-${chain.recipe.segment_number}`,
        segment_index_in_shot: 1,
      };
      if (chain.frameBatchSize != null) {
        await actions.handleGenerateFramePrompts(chain.recipe, {
          targetSegment,
          frameNumber: chain.recipe.workflow_mode === "storyboard" ? chain.recipe.segment_number : 1,
        });
      }
      await actions.handleGenerateVideoPrompts(chain.recipe, { targetSegment });
    }
    await actions.handleGenerateFramePrompts(
      {
        ...recipe(2, "first_frame_chain"),
        guidance_mode: "continuity",
        continuity_source_video_id: 99,
      },
      {
        frameNumber: 1,
        targetSegment: {
          source_shot_id: "shot-2",
          segment_index_in_shot: 1,
        },
      },
    );

    expect(mocks.startChapterVideoFramePrompts).toHaveBeenCalledTimes(4);
    await actions.handleGenerateFramePrompts(recipe(2, "boundary_frames"), {
      frameNumber: 2,
      targetSegment: { source_shot_id: "shot-2", segment_index_in_shot: 1 },
    });
    expect(mocks.startChapterVideoFramePrompts).toHaveBeenCalledTimes(4);
    expect(commonParams.addToast).toHaveBeenCalledWith("请先准备当前片段的首帧提示词", "error");

    await actions.handleGenerateFramePrompts(recipe(2, "boundary_frames"), {
      frameNumber: 3,
      targetSegment: { source_shot_id: "shot-2", segment_index_in_shot: 1 },
    });
    expect(mocks.startChapterVideoFramePrompts).toHaveBeenCalledTimes(4);
    chains.filter((chain) => chain.frameBatchSize != null).forEach((chain, index) => {
      expect(mocks.startChapterVideoFramePrompts).toHaveBeenNthCalledWith(
        index + 1,
        19,
        3,
        expect.objectContaining({
          workflow_mode: chain.recipe.workflow_mode,
          segment_plan_prompt_id: 44,
          target_segment: {
            source_shot_id: `shot-${chain.recipe.segment_number}`,
            segment_index_in_shot: 1,
          },
          prompt_batch_size: chain.frameBatchSize,
          reference_image_ids: chain.recipe.reference_image_ids,
          video_library_image_ids: chain.recipe.video_library_image_ids,
        }),
      );
      expect(
        mocks.startChapterVideoFramePrompts.mock.calls[index]?.[2],
      ).not.toHaveProperty("target_shot_number");
    });

    expect(mocks.startChapterVideoPrompts).toHaveBeenCalledTimes(5);
    chains.forEach((chain, index) => {
      expect(mocks.startChapterVideoPrompts).toHaveBeenNthCalledWith(
        index + 1,
        19,
        3,
        expect.objectContaining({
          workflow_mode: chain.recipe.workflow_mode,
          segment_plan_prompt_id: 44,
          target_segment: {
            source_shot_id: `shot-${chain.recipe.segment_number}`,
            segment_index_in_shot: 1,
          },
          prompt_batch_size: 1,
          reference_image_ids: chain.recipe.reference_image_ids,
          video_library_image_ids: chain.recipe.video_library_image_ids,
        }),
      );
      expect(
        mocks.startChapterVideoPrompts.mock.calls[index]?.[2],
      ).not.toHaveProperty("target_shot_number");
    });

    const segmentIdentity = { source_shot_id: "shot-2", segment_index_in_shot: 1, segment_sha256: "segment-2" };
    const identity = { contract_epoch: 5, source_content_sha256: "source", style_sha256: "style", duration_secs: 6,
      aspect_ratio: "16:9", segment_identities: [segmentIdentity] };
    const firstFrame = {
      id: 50, shot_number: 1, prompt_type: "frame_prompt", workflow_mode: "boundary_frames", style: "片段 2 风格", aspect_ratio: "16:9",
      metadata_json: {
        contract_version: "boundary_frame_segment_local_v4", source_prompt_type: "frame_segment_plan", prompt_output_language: "zh_cn",
        source: {}, generation_asset_fingerprint: { reference_image_ids: [102], video_library_image_ids: [202] },
        video_execution_identity: { ...identity, ...segmentIdentity, segment_number: 2, segment_plan_prompt_id: 44,
          segment_recipe_fingerprint: await sha256Hex(videoSegmentRecipeFrameFingerprintJson(recipe(2, "boundary_frames"))) },
      },
    } as ChapterVideoPrompt;
    const preparedActions = useVideoPromptGenerationActions({
      ...commonParams,
      segmentPlanPrompt: { id: 44, metadata_json: { video_execution_identity: identity, segments: [{ segment_number: 2, ...segmentIdentity }] } } as ChapterVideoPrompt,
      allFramePrompts: [firstFrame],
    });
    const targetSegment = { source_shot_id: "shot-2", segment_index_in_shot: 1 };
    await preparedActions.handleGenerateFramePrompts(recipe(2, "boundary_frames"), { frameNumber: 1, targetSegment });
    expect(mocks.startChapterVideoFramePrompts).toHaveBeenCalledTimes(4);
    await preparedActions.handleGenerateFramePrompts(recipe(2, "boundary_frames"), { frameNumber: 2, targetSegment });
    expect(mocks.startChapterVideoFramePrompts).toHaveBeenCalledTimes(5);
    expect(mocks.startChapterVideoFramePrompts).toHaveBeenLastCalledWith(19, 3,
      expect.objectContaining({ prompt_batch_size: 1, regenerate_existing: false, target_segment: targetSegment }));
  });
});
