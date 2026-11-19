import { apiInvoke } from "./index";
import type { CategoryInfo, PromptEntrySummary, UpdatePromptInput } from "./generated/host";

export type { CategoryInfo, PromptEntrySummary as PromptEntry } from "./generated/host";

export async function promptList(): Promise<PromptEntrySummary[]> {
  return apiInvoke<PromptEntrySummary[]>("prompt_list");
}

export async function promptListCategories(): Promise<CategoryInfo[]> {
  return apiInvoke<CategoryInfo[]>("prompt_list_categories");
}

export async function promptUpdate(input: UpdatePromptInput): Promise<PromptEntrySummary> {
  return apiInvoke<PromptEntrySummary>("prompt_update", { input });
}

export async function promptReset(name: string): Promise<PromptEntrySummary> {
  return apiInvoke<PromptEntrySummary>("prompt_reset", { name });
}
