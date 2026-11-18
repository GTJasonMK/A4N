import { describe, expect, it } from "vitest";
import { splitTemplateSections } from "./promptSections";

describe("prompt sections", () => {
  const source = (content: string) => ({ name: "test", title: "任务说明", content });
  it("separates headings and preserves fields, code blocks and variable expressions", () => {
    const sections = splitTemplateSections(source("先阅读 {{ topic }}。\n\n## 执行步骤\n按顺序完成。\n\n要求：\n```json\n{\"说明\":\"# 不是标题\"}\n```\n保留全部内容。"), true);
    expect(sections.map((part) => part.title)).toEqual(["任务说明", "执行步骤", "要求"]);
    expect(sections[0].value).toContain("{{ topic }}");
    expect(sections[2].value).toContain('```json\n{"说明":"# 不是标题"}\n```');
    expect(sections.every((part) => part.kind === "custom" && part.enabled)).toBe(true);
    expect(new Set(sections.map((part) => part.id)).size).toBe(3);
  });
  it("keeps a template with control flow intact", () => {
    const content = "{% if enabled %}\n## 输出\n按原文处理。\n{% endif %}";
    const sections = splitTemplateSections(source(content), false);
    expect(sections).toHaveLength(1);
    expect(sections[0].value).toBe(content);
    expect(sections[0].enabled).toBe(false);
  });
  it("keeps template comments intact across markdown headings", () => {
    const content = "说明。\n{# 编辑备注\n## 备注内的标题\n#}\n\n## 正文\n{{ topic }}";
    const sections = splitTemplateSections(source(content), true);
    expect(sections).toHaveLength(1);
    expect(sections[0].value).toBe(content);
  });
  it("preserves consecutive headings and fenced markdown headings", () => {
    const sections = splitTemplateSections(source("## A\n## B\n正文\n```md\n## C\n```"), true);
    expect(sections.map((part) => part.title)).toEqual(["", "B"]);
    expect(sections[0].value).toBe("## A");
    expect(sections[1].value).toContain("## C");
  });
});
