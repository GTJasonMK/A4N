import type { PromptAssemblyBlock, PromptAssemblyTemplateSource } from "../../../api/generated/host";

export const splitTemplateSections = (source: PromptAssemblyTemplateSource, enabled: boolean): PromptAssemblyBlock[] => {
  const section = (title: string, value: string): PromptAssemblyBlock => ({
    id: crypto.randomUUID(), title, kind: "custom", value: value.trim(), enabled,
  });
  // Template statements and comments may span headings; splitting them would break rendering.
  if (/\{[%#]/.test(source.content)) return [section(source.title, source.content)];
  const result: PromptAssemblyBlock[] = [];
  let title = source.title;
  let lines: string[] = [];
  let fence = "";
  const flush = () => {
    if (lines.join("\n").trim()) result.push(section(title, lines.join("\n")));
    lines = [];
  };
  for (const line of source.content.split("\n")) {
    const marker = line.trim().match(/^(`{3,}|~{3,})/);
    if (marker) {
      if (!fence) fence = marker[1];
      else if (marker[1][0] === fence[0] && marker[1].length >= fence.length) fence = "";
      lines.push(line);
      continue;
    }
    const heading = !fence && (line.match(/^#{1,3}\s+(.+?)\s*#*\s*$/)
      ?? line.match(/^([^\s#`{}][^。！？]{1,30})[：:]\s*$/));
    if (heading) {
      // Preserve empty headings as content instead of silently dropping them.
      if (lines.join("\n").trim()) flush();
      else if (title !== source.title) result.push(section("", `## ${title}`));
      title = heading[1];
    } else {
      lines.push(line);
    }
  }
  if (!lines.join("\n").trim() && title !== source.title) result.push(section("", `## ${title}`));
  else flush();
  return result.length ? result : [section(source.title, source.content)];
};
