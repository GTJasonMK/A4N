const commands = { llm: "list_llm_config", image: "list_image_configs", video: "list_video_configs", embedding: "list_embedding_config" };
const limits = { max_reference_images: null, max_duration_secs: null, tools: null, vision: null, last_frame: null };
const textOptions = { reasoning_replay: false, prompt_cache_options: false, native_json_schema: true };
const adapters = Object.entries({ llm: "llm-chat-completions", image: "openai-compatible-image", video: "openai-compatible-video", embedding: "embedding-api" })
  .map(([modality, id]) => ({ id, modality, display_name: modality, requires_connection: true, requires_api_key: false, supports_model_discovery: true, limits, min_duration_secs: modality === "video" ? 1 : null }));

export function providerModelFixtures(input, scope = "system") {
  const services = adapters.map((adapter) => ({ id: adapter.modality, name: adapter.display_name, adapter: adapter.id, enabled: true, api_key_required: false, default_base_url: "https://ui.invalid/v1", trusted_internal_origin: false, model_presets: [], limits, text_options: adapter.modality === "llm" ? textOptions : { ...textOptions, native_json_schema: false } }));
  const result = {
    list_model_provider_catalog: { providers: [{ id: "ui-fixture", name: "示例厂家", enabled: true, revision: 1, services }], adapters },
    list_provider_connections: [{ id: 1, provider_id: "ui-fixture", name: "创作连接", scope, base_url: "https://ui.invalid/v1", has_api_key: false, revision: 1 }],
  };
  for (const [index, [kind, command]] of Object.entries(commands).entries()) {
    result[command] = (input[command] ?? []).map(({ api_key_encrypted: _key, local_model_path: _path, ...model }, modelIndex) => ({
      ...model, id: model.id ?? (index + 1) * 10000 + modelIndex, revision: 1,
      is_default: model.is_default ?? modelIndex === 0, available: true, effective_limits: limits,
      binding: { provider_id: "ui-fixture", service_id: kind, connection_id: 1, scope },
      provider: kind === "llm" ? "custom-chat-completions" : undefined,
      backend: kind === "embedding" ? "api" : adapters[index].id,
      base_url: "https://ui.invalid/v1", has_api_key: false,
    }));
  }
  return result;
}

export function accountModelFixtures(models) {
  return providerModelFixtures(Object.fromEntries(Object.entries(commands).map(([kind, command]) => [command, models[kind] ?? []])), "personal");
}
