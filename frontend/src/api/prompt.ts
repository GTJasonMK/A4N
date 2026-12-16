import { apiInvoke } from "./index";
import type { ContentDocumentRecord, ContentDocumentSummary, ListContentDocumentsInput, SaveContentDocumentInput } from "./generated/host";
import type { ProjectPromptRevisionSummary } from "./generated/host";
import type { CategoryInfo, PreviewPromptInput, PromptPreview, PromptEntrySummary, PromptVersionSummary, UpdatePromptInput, RunPromptTrialInput, PromptTrialResult, ProjectPromptOverrideSummary, SetOverrideInput, RemoveOverrideInput } from "./generated/host";

export type { CategoryInfo, PromptEntrySummary as PromptEntry } from "./generated/host";

export async function promptList(): Promise<PromptEntrySummary[]> {
  return apiInvoke<PromptEntrySummary[]>("prompt_list");
}

export function promptProjectOverrides(projectId: number): Promise<ProjectPromptOverrideSummary[]> {
  return apiInvoke("prompt_list_project_overrides", { projectId });
}

export function promptProjectHistory(project_id: number, name: string): Promise<ProjectPromptRevisionSummary[]> {
  return apiInvoke("prompt_project_history", { input: { project_id, name } });
}

export function promptSetProjectOverride(input: SetOverrideInput): Promise<void> {
  return apiInvoke("prompt_set_project_override", { input });
}

export function promptRemoveProjectOverride(input: RemoveOverrideInput): Promise<void> {
  return apiInvoke("prompt_remove_project_override", { input });
}

export async function promptListCategories(): Promise<CategoryInfo[]> {
  return apiInvoke<CategoryInfo[]>("prompt_list_categories");
}

export async function promptUpdate(input: UpdatePromptInput): Promise<PromptEntrySummary> {
  return apiInvoke<PromptEntrySummary>("prompt_update", { input });
}

export async function promptReset(name: string, expected_version: string): Promise<PromptEntrySummary> {
  return apiInvoke<PromptEntrySummary>("prompt_reset", { input: { name, expected_version } });
}

export function promptPreviewRequest(input: PreviewPromptInput): Promise<PromptPreview> {
  return apiInvoke<PromptPreview>("prompt_preview_request", { input });
}

export function promptRunTrial(input: RunPromptTrialInput): Promise<PromptTrialResult> {
  return apiInvoke<PromptTrialResult>("prompt_run_trial", { input });
}

export function promptTrialHistory(name: string): Promise<PromptTrialResult[]> {
  return apiInvoke<PromptTrialResult[]>("prompt_trial_history", { name });
}

export function promptVersionHistory(name: string): Promise<PromptVersionSummary[]> {
  return apiInvoke<PromptVersionSummary[]>("prompt_version_history", { name });
}

export function promptVersionDiff(name: string, version_a: string, version_b: string): Promise<string> {
  return apiInvoke<string>("prompt_version_diff", { input: { name, version_a, version_b } });
}

export function contentDocumentList(input: ListContentDocumentsInput): Promise<ContentDocumentSummary[]> {
  return apiInvoke("content_document_list", { input });
}

export function contentDocumentGet(project_id: number, document_id: number): Promise<ContentDocumentRecord> {
  return apiInvoke("content_document_get", { input: { project_id, document_id } });
}

export function contentDocumentSave(input: SaveContentDocumentInput): Promise<ContentDocumentRecord> {
  return apiInvoke("content_document_save", { input });
}
