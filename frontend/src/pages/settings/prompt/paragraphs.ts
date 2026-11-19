export interface PromptParagraph {
  id: string;
  text: string;
  separator: string;
}

export const splitPromptParagraphs = (content: string): PromptParagraph[] => {
  const paragraphs: PromptParagraph[] = [];
  const lines = content.match(/[^\r\n]*(?:\r\n|\n|\r|$)/g) ?? [];
  let offset = 0;
  let start = 0;
  let fence = "";
  let templateDepth = 0;
  let comment = false;
  let expression = false;
  let lastLine = "";
  for (let index = 0; index < lines.length; index += 1) {
    const line = lines[index];
    const trimmed = line.trim();
    if (!trimmed && !fence && !templateDepth && !comment && !expression && !/^#{1,6}\s/.test(lastLine)) {
      let end = offset;
      const newline = content.slice(start, end).match(/(?:\r\n|\r|\n)$/)?.[0];
      if (newline) end -= newline.length;
      let next = offset + line.length;
      while (index + 1 < lines.length && !lines[index + 1].trim()) next += lines[++index].length;
      if (content.slice(start, end).trim()) {
        paragraphs.push({ id: crypto.randomUUID(), text: content.slice(start, end), separator: content.slice(end, next) });
        start = next;
      }
      offset = next;
      continue;
    }
    const marker = trimmed.match(/^(`{3,}|~{3,})/);
    if (marker && !templateDepth && !comment && !expression) {
      if (!fence) fence = marker[1];
      else if (marker[1][0] === fence[0] && marker[1].length >= fence.length && new RegExp(`^${marker[1][0]}+$`).test(trimmed)) fence = "";
    }
    if (!fence && !marker) {
      for (const token of line.matchAll(/\{#|#\}|\{\{|\}\}|\{%-?\s*(\w+)[\s\S]*?-?%\}/g)) {
        if (token[0] === "{#") comment = true;
        else if (token[0] === "#}") comment = false;
        else if (!comment) {
          if (token[0] === "{{") expression = true;
          else if (token[0] === "}}") expression = false;
          else if (!expression && ["if", "for", "macro", "filter", "block", "raw"].includes(token[1])) templateDepth += 1;
          else if (!expression && /^end(if|for|macro|filter|block|raw)$/.test(token[1])) templateDepth = Math.max(0, templateDepth - 1);
        }
      }
    }
    if (trimmed) lastLine = trimmed;
    offset += line.length;
  }
  if (start < content.length || paragraphs.length === 0) paragraphs.push({ id: crypto.randomUUID(), text: content.slice(start), separator: "" });
  return paragraphs;
};

export const joinPromptParagraphs = (paragraphs: PromptParagraph[]): string => paragraphs
  .map((paragraph, index) => {
    if (index === paragraphs.length - 1) return paragraph.text + paragraph.separator;
    const newlines = paragraph.separator.match(/\r\n|\r|\n/g) ?? [];
    return paragraph.text + paragraph.separator + (newlines[0] ?? "\n").repeat(Math.max(0, 2 - newlines.length));
  })
  .join("");
