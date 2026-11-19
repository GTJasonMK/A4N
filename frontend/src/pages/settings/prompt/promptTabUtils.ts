import type { PromptEntry } from "../../../api/prompt";

interface PromptFilters {
  activeCategory: string;
  keyword: string;
}

export const filterPrompts = (
  prompts: PromptEntry[],
  filters: PromptFilters,
): PromptEntry[] => {
  const keyword = filters.keyword.trim().toLowerCase();
  return prompts.filter((prompt) => {
    if (filters.activeCategory !== "all" && prompt.category !== filters.activeCategory) {
      return false;
    }
    if (!keyword) return true;
    return (
      prompt.name.toLowerCase().includes(keyword) ||
      prompt.title.toLowerCase().includes(keyword) ||
      prompt.description.toLowerCase().includes(keyword)
    );
  });
};
