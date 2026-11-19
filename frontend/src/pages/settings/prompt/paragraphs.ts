export interface PromptParagraph {
  id: string;
  text: string;
  separator: string;
}

const blockCommands = new Set(["if", "for", "macro", "filter", "block"]);

const templateEnd = (content: string, start: number, closing: string): number => {
  let quote = "";
  for (let index = start + 2; index < content.length; index += 1) {
    const character = content[index];
    if (quote) {
      if (character === "\\") index += 1;
      else if (character === quote) quote = "";
    } else if (character === '"' || character === "'" || character === "`") {
      quote = character;
    } else if (content.startsWith(closing, index)) {
      return index + closing.length;
    }
  }
  // 未闭合的编辑草稿保持完整，模板语法由保存接口校验。
  return content.length;
};

const protectedSpans = (content: string): { start: number; end: number }[] => {
  const spans: { start: number; end: number }[] = [];
  const tokens = /\{#|\{\{|\{%/g;
  let depth = 0;
  let blockStart = 0;
  for (let token = tokens.exec(content); token; token = tokens.exec(content)) {
    let end: number;
    let command = "";
    if (token[0] === "{#") {
      const closing = content.indexOf("#}", tokens.lastIndex);
      end = closing < 0 ? content.length : closing + 2;
    } else {
      end = templateEnd(content, token.index, token[0] === "{{" ? "}}" : "%}");
      if (token[0] === "{%") {
        command = content.slice(token.index + 2, end - 2).match(/^[-\s]*(\w+)/)?.[1] ?? "";
        if (command === "raw") {
          const closing = /{%-?\s*endraw\s*-?%}/g;
          closing.lastIndex = end;
          const match = closing.exec(content);
          end = match ? match.index + match[0].length : content.length;
        }
      }
    }
    if (blockCommands.has(command)) {
      if (depth === 0) blockStart = token.index;
      depth += 1;
    } else if (/^end(if|for|macro|filter|block)$/.test(command) && depth > 0) {
      depth -= 1;
      if (depth === 0) spans.push({ start: blockStart, end });
    } else if (depth === 0) {
      spans.push({ start: token.index, end });
    }
    tokens.lastIndex = end;
  }
  if (depth > 0) spans.push({ start: blockStart, end: content.length });

  const fences = /^[ \t]*(`{3,}|~{3,})[^\r\n]*/gm;
  for (let token = fences.exec(content); token; token = fences.exec(content)) {
    const marker = token[1];
    const closing = new RegExp(`^[ \\t]*${marker[0]}{${marker.length},}[ \\t]*\\r?$`, "gm");
    closing.lastIndex = fences.lastIndex;
    const match = closing.exec(content);
    const end = match ? match.index + match[0].length : content.length;
    spans.push({ start: token.index, end });
    fences.lastIndex = end;
  }
  const merged: { start: number; end: number }[] = [];
  for (const span of spans.sort((left, right) => left.start - right.start)) {
    const previous = merged.at(-1);
    if (previous && span.start <= previous.end) previous.end = Math.max(previous.end, span.end);
    else merged.push(span);
  }
  return merged;
};

export const splitPromptParagraphs = (content: string): PromptParagraph[] => {
  const paragraphs: PromptParagraph[] = [];
  const lines = content.match(/[^\r\n]*(?:\r\n|\n|\r|$)/g) ?? [];
  const spans = protectedSpans(content);
  let spanIndex = 0;
  let offset = 0;
  let start = 0;
  let lastLine = "";
  for (let index = 0; index < lines.length; index += 1) {
    const line = lines[index];
    const trimmed = line.trim();
    while (spanIndex < spans.length && spans[spanIndex].end <= offset) spanIndex += 1;
    const span = spans[spanIndex];
    const insideBlock = span && span.start <= offset && offset < span.end;
    if (!trimmed && !insideBlock && !/^#{1,6}\s/.test(lastLine)) {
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
