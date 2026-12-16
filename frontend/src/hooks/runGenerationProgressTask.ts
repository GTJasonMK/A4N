/**
 * 把 ProgressDialog 接到唯一 generation client。
 *
 * 规则：
 * - 取消只走 generationClient.cancel
 * - 进度只来自 generation store / waitForTerminal
 */
import { generationClient } from "../api/generationTasks";
import type { GenerationTaskHandle } from "../api/generated/generationContracts";
import type { GenerationTaskViewState } from "../utils/generationEventReducer";
import { generationProgressMeta } from "../utils/generationProgressMeta";
import type { ProgressTaskControl, ProgressTaskOptions, RunProgressTask } from "./useProgressTask";

export type GenerationProgressUiOptions = Omit<
  ProgressTaskOptions,
  "total" | "cancelTaskId" | "cancelTask" | "progressSource" | "pollProgress"
>;

/** 显示最新更新的文本流，同序号优先正式正文。 */
const STREAM_PRIORITY = ["main", "raw_json"];

export function pickDisplayStreamText(
  streams: GenerationTaskViewState["streams"],
): string | null {
  const latestStream = Object.entries(streams)
    .filter(([, stream]) => stream?.text)
    .reduce<[string, GenerationTaskViewState["streams"][string]] | null>(
      (latest, entry) =>
        latest == null || (entry[1].lastSequence ?? 0) >= (latest[1].lastSequence ?? 0)
          ? entry
          : latest,
      null,
    );
  // Snapshots preserve stream creation order, but do not carry each delta's sequence.
  if (latestStream?.[0].startsWith("preview.") && !latestStream[1].lastSequence) {
    return latestStream[1].text;
  }
  for (const id of STREAM_PRIORITY) {
    const text = streams[id]?.text;
    if (text && (streams[id]?.lastSequence ?? 0) >= (latestStream?.[1].lastSequence ?? 0)) {
      return text;
    }
  }
  return latestStream?.[1].text ?? null;
}

export async function runGenerationProgressTaskThen<T>(
  runProgressTask: RunProgressTask,
  handle: GenerationTaskHandle,
  options: GenerationProgressUiOptions,
  afterTerminal: (
    task: GenerationTaskViewState,
    control: ProgressTaskControl,
  ) => Promise<T> | T,
  onUpdate?: (task: GenerationTaskViewState | null) => void,
): Promise<T> {
  return runProgressTask(
    {
      ...options,
      streaming: true,
      progressSource: "events",
      cancelTaskId: handle.task_id,
      cancelTask: async () => {
        await generationClient.cancel(handle);
      },
    },
    async (control) => {
      const task = await waitForGenerationProgress(handle, control, onUpdate);
      return afterTerminal(task, control);
    },
  );
}

export function waitForGenerationProgress(
  handle: GenerationTaskHandle,
  control: ProgressTaskControl,
  onUpdate?: (task: GenerationTaskViewState | null) => void,
): Promise<GenerationTaskViewState> {
  let previousProgress: GenerationTaskViewState["progress"] = null;
  return generationClient.waitForTerminal(handle, (current) => {
    applyGenerationProgress(current, control, previousProgress);
    previousProgress = current?.progress ?? null;
    onUpdate?.(current);
  });
}

function applyGenerationProgress(
  task: GenerationTaskViewState | null,
  control: ProgressTaskControl,
  previousProgress: GenerationTaskViewState["progress"],
): void {
  const progress = task?.progress;
  if (progress && progress !== previousProgress) {
    if (!task.started) {
      throw new Error("生成进度缺少 started.task_kind");
    }
    control.setProgress(
      progress.message,
      progress.current ?? undefined,
      progress.total ?? undefined,
      generationProgressMeta(progress, task.started.task_kind),
    );
  }
  const stream = task ? pickDisplayStreamText(task.streams) : null;
  if (stream) control.setStreamText(stream);
}
