import { expect, it } from "vitest";
import { applyModelPreset, modelForm, modelInput, parseImageSizes, videoDurationRange } from "./modelForm";
const binding = { provider_id: "vendor", service_id: "image", connection_id: 4, scope: "personal" as const };
it("intersects service and protocol duration limits without imposing a model preset", () => {
  const limits = { max_duration_secs: 60, max_reference_images: null, tools: null, vision: null, last_frame: null };
  const adapter = { min_duration_secs: 1, limits };
  expect(videoDurationRange(adapter, undefined)).toEqual({ min: 1, max: 60 });
  expect(videoDurationRange(adapter, { limits: { ...limits, max_duration_secs: 15 } })).toEqual({ min: 1, max: 15 });
  expect(videoDurationRange(adapter, { limits: { ...limits, max_duration_secs: 90 } })).toEqual({ min: 1, max: 60 });
});
it("parses supported image sizes without accepting empty or malformed dimensions", () => {
  expect(parseImageSizes("1024x1024, 1536 × 1024")).toEqual([{ width: 1024, height: 1024 }, { width: 1536, height: 1024 }]);
  for (const value of ["", "0x1024", "1024", "1024x1024,", "1x9007199254740992"]) expect(() => parseImageSizes(value)).toThrow();
});
it("keeps connection bindings separate from text parameters and rejects non-object options", () => {
  const form = modelForm(undefined, "chat", "4");
  form.name = "text"; form.model = "test"; form.options = '{"reasoning_effort":"low"}';
  const input = modelInput("llm", form, binding);
  expect(input.binding).toEqual(binding);
  expect(input.extra_body_json).toEqual({ reasoning_effort: "low" });
  expect(input).not.toHaveProperty("api_key");
  expect(input).not.toHaveProperty("base_url");
  form.options = "[]";
  expect(() => modelInput("llm", form, binding)).toThrow("invalid_options");
});
it("applies a server preset without changing the connection binding", () => {
  const form = modelForm(undefined, "responses", "9");
  const next = applyModelPreset(form, {
    model: "gpt-test",
    name: "GPT test",
    aliases: [],
    parameters: { modality: "llm", max_context_tokens: 128000, max_output_tokens: 8192 },
  }, "llm");
  expect(next.model).toBe("gpt-test");
  expect(next.numbers.max_context_tokens).toBe(128000);
  expect(next.connectionId).toBe("9");
});
it("applies embedding presets without changing the request model owner or connection", () => {
  const form = modelForm(undefined, "embedding", "7");
  const next = applyModelPreset(form, { model: "text-embedding-3-small", name: "OpenAI embedding", aliases: [], parameters: { modality: "embedding", dimension: 1536, batch_size: 32 } }, "embedding");
  expect(next.numbers.dimension).toBe(1536);
  expect(next.numbers.batch_size).toBe(32);
  expect(next.connectionId).toBe("7");
  expect(next.serviceId).toBe("embedding");
});
