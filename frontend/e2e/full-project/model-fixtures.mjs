const editableFields = {
  llm: ["name", "model", "binding", "pricing", "max_concurrent", "timeout_secs", "max_context_tokens", "max_output_tokens", "agent_protocol", "extra_body_json"],
  image: ["name", "model", "binding", "pricing", "max_concurrent", "supported_sizes"],
};

export function fixtureModelInput(kind, current, model, patch = {}) {
  if (!editableFields[kind]) throw new Error(`Unsupported fixture modality: ${kind}`);
  const values = { ...current, ...patch, model };
  return Object.fromEntries(editableFields[kind].filter((key) => key in values).map((key) => [key, values[key]]));
}

export async function configureBrowserFixtureModel(kind, model, patch = {}) {
  const { callBrowserApiCommand } = await import("./webApi.mjs");
  const list = kind === "llm" ? "list_llm_config" : "list_image_configs";
  const models = await callBrowserApiCommand(list, { scope: "personal" });
  const current = models.find((item) => patch.name && item.name === patch.name && item.id > 0)
    ?? models.find((item) => item.is_default && item.id > 0);
  if (!current) throw new Error(`Missing personal ${kind} model from the isolated CLI fixture`);
  const defaults = kind === "llm" ? { max_context_tokens: 128_000, max_output_tokens: 20_000, max_concurrent: 2 } : {};
  const config = fixtureModelInput(kind, current, model, { ...defaults, ...patch });
  const saved = await callBrowserApiCommand(kind === "llm" ? "update_llm_config" : "update_image_config", {
    configId: current.id, input: { expected_revision: current.revision, config },
  });
  await callBrowserApiCommand(kind === "llm" ? "set_default_llm_config" : "set_default_image_config", { configId: saved.id, scope: "personal" });
  const selected = (await callBrowserApiCommand(list, { scope: "personal" })).find((item) => item.id === saved.id);
  if (!selected?.is_default || selected.model !== model) throw new Error(`Fixture ${kind} model was not selected`);
  return selected;
}
