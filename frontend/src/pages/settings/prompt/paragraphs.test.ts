import { describe, expect, it } from "vitest";
import { joinPromptParagraphs, splitPromptParagraphs } from "./paragraphs";

describe("prompt paragraph editing", () => {
  it("shows paragraphs immediately and preserves untouched text exactly", () => {
    for (const source of ["", "首段。\n\n第二段。\n", "  前导空格\r\n\r\n第二段\r\n", "\n\n## 任务\n\n说明内容。\n\n下一段。\n\n"]) {
      expect(joinPromptParagraphs(splitPromptParagraphs(source))).toBe(source);
    }
    expect(splitPromptParagraphs("角色职责。\n\n任务目标。\n\n写作要求。")).toHaveLength(3);
  });
  it("keeps code, template conditions, expressions and comments together", () => {
    for (const block of [
      "```json\n{\n\n  \"value\": 1\n}\n```",
      "{% if topic %}\n第一段。\n\n第二段。\n{% endif %}",
      "{# 说明\n\n更多说明 #}",
      "{{\n\n topic\n}}",
      "{% if\n\n topic %}\n第一段。\n\n第二段。\n{% endif %}",
      "{% raw %}\n示例：{% endif %}\n\n保留原样。\n{% endraw %}",
      '{{ "第一行 }}\n\n第二行" }}',
      "```text\n{% if topic %}\n正文。\n```\n\n块外正文。\n{% endif %}",
    ]) {
      const source = "开头。\n\n" + block + "\n\n结尾。";
      const paragraphs = splitPromptParagraphs(source);
      expect(paragraphs).toHaveLength(3);
      expect(paragraphs[1].text).toBe(block);
      expect(joinPromptParagraphs(paragraphs)).toBe(source);
    }
  });
  it("keeps an added paragraph separate after saving templates with a trailing newline", () => {
    for (const newline of ["\n", "\r\n"]) {
      const paragraphs = splitPromptParagraphs("原有内容。" + newline);
      const content = joinPromptParagraphs([...paragraphs, { id: "new", text: "新增内容。", separator: "" }]);
      expect(content).toBe("原有内容。" + newline + newline + "新增内容。");
      expect(splitPromptParagraphs(content).map((part) => part.text)).toEqual(["原有内容。", "新增内容。"]);
    }
  });
  it("keeps a heading with its paragraph and supports reordering, additions and deletions", () => {
    const paragraphs = splitPromptParagraphs("## 任务目标\n\n先完成任务。\n\n保留事实。");
    expect(paragraphs).toHaveLength(2);
    expect(paragraphs[0].text).toBe("## 任务目标\n\n先完成任务。");
    const reordered = [paragraphs[1], paragraphs[0]];
    expect(joinPromptParagraphs(reordered)).toContain("保留事实。\n\n## 任务目标");
    const added = { id: "new", text: "补充要求。", separator: "" };
    expect(joinPromptParagraphs([paragraphs[1], added])).toBe("保留事实。\n\n补充要求。");
  });
});
