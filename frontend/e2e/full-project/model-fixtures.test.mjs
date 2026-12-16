import assert from "node:assert/strict";
import test from "node:test";
import { fixtureModelInput } from "./model-fixtures.mjs";

test("fixture model updates preserve bindings and omit identities and readonly metadata", () => {
  const current = { id: 1, revision: 7, is_default: true, name: "fixture", model: "old", binding: { provider_id: "openai", connection_id: 2, service_id: "chat", scope: "personal" },
    max_context_tokens: 128000, max_output_tokens: 8192, max_concurrent: 1, timeout_secs: 180, agent_protocol: "native_tool_calling", extra_body_json: null,
    has_api_key: true, effective_limits: {}, api_key_encrypted: "fixture-only" };
  const result = fixtureModelInput("llm", current, "new", { max_output_tokens: 20000, id: 9 });
  assert.deepEqual(Object.keys(result).sort(), ["name", "model", "binding", "max_context_tokens", "max_output_tokens", "max_concurrent", "timeout_secs", "agent_protocol", "extra_body_json"].sort());
  assert.equal(result.model, "new");
  assert.equal(result.max_output_tokens, 20000);
  assert.deepEqual(result.binding, current.binding);
  assert.equal(current.model, "old");
});

test("image fixtures retain supported sizes and reject unknown modalities", () => {
  const sizes = [{ width: 1024, height: 1024 }];
  assert.deepEqual(fixtureModelInput("image", { name: "image", supported_sizes: sizes, dimension: 384 }, "image-slow"), {
    name: "image", model: "image-slow", supported_sizes: sizes,
  });
  assert.throws(() => fixtureModelInput("unknown", {}, "model"), /Unsupported fixture modality/);
});
