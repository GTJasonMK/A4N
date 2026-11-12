import type { ProjectImportAnalysisProgress, ReverseEngineeringTarget } from "../../../api/import";
import type { ProgressSnapshot } from "../../../api/progress";

export const formalReverseNotice = (
  successMessage: string,
  warnings: string[],
  separator: string,
): { message: string; tone: "info" | "success" } => ({
  message: warnings.length > 0 ? `${successMessage}${separator}${warnings.join(separator)}` : successMessage,
  tone: warnings.length > 0 ? "info" : "success",
});

export const REVERSE_CONTEXT_LIMITS: Record<ReverseEngineeringTarget, number> = {
  blueprint: 50,
  outline: 100,
  part_outline: 200,
};

export const importAnalysisProgressSnapshot = (
  progress: ProjectImportAnalysisProgress,
): ProgressSnapshot => {
  const stage = progress.stages.generating_analysis_data;
  return {
    current: progress.status === "completed" ? stage.total : stage.completed,
    total: stage.total,
    message: progress.message,
  };
};
