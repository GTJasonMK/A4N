export function promptEntryFixture({ content, ...entry }) {
  const definition = {
    schema_version: 1, task: entry.category, stage: entry.name, compiled_from: null,
    request_kind: "chat", imports: [], bindings: [], bound_sources: [],
    regions: [{ id: "goal", title: "角色与目标", kind: "goal", enabled: true, content }],
    messages: [
      { id: "instructions", role: "system", source: { kind: "regions", region_ids: ["goal"] } },
      { id: "input", role: "user", source: { kind: "input" } },
    ],
    parameters: { temperature: null, max_output_tokens: null }, output_contract: null,
  };
  return { ...entry, definition, default_definition: structuredClone(definition), output_definitions: [{ format: "text", name: entry.name }] };
}
