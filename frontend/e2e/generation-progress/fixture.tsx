import { createRoot } from "react-dom/client";
import { generationClient } from "../../src/api/generationTasks";
import type { GenerationTaskViewState } from "../../src/utils/generationEventReducer";
import { createGenerationTaskViewState } from "../../src/utils/generationEventReducer";
import { ProgressTaskProvider, useProgressTask } from "../../src/hooks/useProgressTask";
import { runGenerationProgressTaskThen } from "../../src/hooks/runGenerationProgressTask";
import { I18nProvider } from "../../src/i18n";
import "../../src/index.css";

let active: {
  state: GenerationTaskViewState;
  update: (task: GenerationTaskViewState) => void;
  resolve: (task: GenerationTaskViewState) => void;
  reject: (error: Error) => void;
} | null = null;
const errors: string[] = [];
window.addEventListener("error", (event) => errors.push(String(event.error)));
window.addEventListener("unhandledrejection", (event) => errors.push(String(event.reason)));
generationClient.waitForTerminal = (handle, update) => new Promise((resolve, reject) => {
  active = { state: { ...createGenerationTaskViewState(handle), started: {
    delivery_mode: "stream", task_kind: "llm_call", root_task_id: handle.task_id,
  } }, update: (task) => update?.(task), resolve, reject };
});
generationClient.cancel = async (handle) => {
  active?.reject(new Error("Generation task cancelled"));
  return { ...handle, status: "cancelled" };
};
Object.assign(window, { progressFixture: {
  errors,
  emit(stage: string, text: string | null) {
    if (!active) throw new Error("No active fixture task");
    const sequence = active.state.nextSequence;
    active.state = { ...active.state,
      progress: { stage_code: stage, phase_kind: stage === "model_output_correction" ? "validate" : stage === "asset_generation" ? "asset_generation" : "model_stream",
        message: stage === "model_output_correction" ? "输出未通过校验，正在纠正" : "正在生成", current: 81, total: 100,
        severity: "info", estimated: false },
      nextSequence: sequence + 1,
      streams: text ? { ...active.state.streams, [stage === "model_output_correction" ? "correction" : "main"]: {
        text, nextOffset: new TextEncoder().encode(text).length, version: sequence, lastSequence: sequence,
      } } : active.state.streams,
    };
    active.update(active.state);
  },
  finish(error?: string) {
    if (!active) throw new Error("No active fixture task");
    if (error) active.reject(new Error(error));
    else active.resolve({ ...active.state, taskStatus: "completed", terminalReceived: true });
  },
} });

function Fixture() {
  const { runProgressTask } = useProgressTask();
  const start = (modality: string) => {
    const handle = { task_id: crypto.randomUUID(), attempt: 1, event_schema_version: 1, status: "running" as const };
    void runGenerationProgressTaskThen(runProgressTask, handle, {
      title: `生成${modality}`, startMessage: "正在准备", successMessage: "生成完成", errorMessage: "生成失败",
    }, () => undefined).catch(() => {});
  };
  return <main className="min-h-dvh bg-book-bg p-6 text-book-text-main">
    {["文本", "图片", "视频"].map((modality) => <button key={modality} type="button"
      className="pyqt-btn mr-3" onClick={() => start(modality)}>{modality}</button>)}
  </main>;
}
createRoot(document.getElementById("root")!).render(
  <I18nProvider initialLocale="zh-CN"><ProgressTaskProvider><Fixture /></ProgressTaskProvider></I18nProvider>,
);
