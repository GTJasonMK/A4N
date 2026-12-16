import { describe, expect, it } from "vitest";
import type { PromptDefinition } from "../../../api/generated/host";
import { addPromptRegion, movePromptMessage, movePromptRegion, parsePromptDefinitionDraft, removePromptRegion } from "./promptDefinitionDraft";

const definition = (): PromptDefinition => ({
  schema_version: 1, task: "writing", stage: "chapter", compiled_from: null, request_kind: "chat", imports: [], bindings: [], bound_sources: [], output_contract: null,
  parameters: { temperature: null, max_output_tokens: null },
  regions: [
    { id: "goal", title: "目标", kind: "goal", enabled: true, content: "先保留事实。\n\n---\n\n保持原文。" },
    { id: "method", title: "方法", kind: "method", enabled: true, content: "{% if topic %}\n\n{{ topic }}\n{% endif %}" },
  ],
  messages: [
    { id: "instructions", role: "system", source: { kind: "regions", region_ids: ["goal", "method"] } },
    { id: "input", role: "user", source: { kind: "input" } },
  ],
});

describe("prompt definition draft", () => {
  it("keeps complete regions and message bindings in the shared JSON draft", () => {
    const source = definition();
    const parsed = parsePromptDefinitionDraft(JSON.stringify(source));
    expect(parsed).toEqual(source);
    expect(parsed.regions[0].content).toContain("\n\n---\n\n");
    expect(() => parsePromptDefinitionDraft("{\"regions\":")).toThrow();
    expect(() => parsePromptDefinitionDraft(JSON.stringify({ ...source, regions: [null] }))).toThrow();
  });

  it("moves actual request references without rewriting region contents", () => {
    const source = definition();
    const moved = movePromptRegion(source, "method", -1);
    expect(moved.messages[0].source).toEqual({ kind: "regions", region_ids: ["method", "goal"] });
    expect(moved.regions).toEqual(source.regions);
    expect(source.messages[0].source).toEqual({ kind: "regions", region_ids: ["goal", "method"] });
  });

  it("removes references along with regions and preserves the runtime input", () => {
    const removed = removePromptRegion(removePromptRegion(definition(), "goal"), "method");
    expect(removed.regions).toEqual([]);
    expect(removed.messages).toEqual([{ id: "input", role: "user", source: { kind: "input" } }]);
    const added = addPromptRegion(removed, "example", "示例");
    expect(added.regions).toHaveLength(1);
    expect(added.regions[0].enabled).toBe(false);
    expect(added.messages[0].source).toEqual({ kind: "regions", region_ids: [added.regions[0].id] });
  });

  it("moves message bindings as a whole and keeps history roles opaque", () => {
    const source = definition();
    source.messages.push({ id: "history", role: null, source: { kind: "history" } });
    const moved = movePromptMessage(source, "history", -1);
    expect(moved.messages.map((message) => message.id)).toEqual(["instructions", "history", "input"]);
    expect(moved.messages[1]).toEqual(source.messages[2]);
    expect(parsePromptDefinitionDraft(JSON.stringify(moved))).toEqual(moved);
    const forged = { ...source, messages: [{ id: "history", role: "assistant", source: { kind: "history" } }] };
    expect(() => parsePromptDefinitionDraft(JSON.stringify(forged))).toThrow();
  });

  it("edits component regions without introducing unused request messages", () => {
    const component = { ...definition(), request_kind: "component" as const, messages: [] };
    const added = addPromptRegion(component, "method", "新方法");
    expect(added.messages).toEqual([]);
    const moved = movePromptRegion(added, "method", -1);
    expect(moved.regions[0].id).toBe("method");
    expect(component.regions[0].id).toBe("goal");
  });

  it("keeps media regions in a user message when rebuilding an emptied draft", () => {
    const media = { ...definition(), request_kind: "image" as const, regions: [], messages: [] };
    const added = addPromptRegion(media, "style", "风格");
    expect(added.messages).toEqual([{ id: expect.any(String), role: "user", source: { kind: "regions", region_ids: [added.regions[0].id] } }]);
    expect(added.regions[0].enabled).toBe(false);
  });
});
