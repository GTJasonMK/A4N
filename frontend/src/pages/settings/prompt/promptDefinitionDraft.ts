import type { PromptDefinition, PromptEntrySummary, PromptRegion, PromptRegionKind } from "../../../api/generated/host";
import { isJsonRecord } from "../../../utils/jsonRecord";

export const promptDefinitionDraft = (prompt: PromptEntrySummary): string =>
  JSON.stringify(prompt.definition, null, 2);

export function parsePromptDefinitionDraft(source: string): PromptDefinition {
  const value: unknown = JSON.parse(source);
  if (!isJsonRecord(value) || value.schema_version !== 1 || typeof value.task !== "string"
    || typeof value.stage !== "string" || !Array.isArray(value.regions) || !Array.isArray(value.messages)
    || !["chat", "component", "image", "video"].includes(String(value.request_kind))
    || !Array.isArray(value.imports) || !Array.isArray(value.bindings) || !isJsonRecord(value.parameters)) throw new Error("Invalid prompt definition");
  for (const binding of value.bindings) {
    if (!isJsonRecord(binding) || typeof binding.variable !== "string" || typeof binding.producer !== "string"
      || typeof binding.required !== "boolean" || (binding.field_id !== null && typeof binding.field_id !== "string")) throw new Error("Invalid content binding");
  }
  for (const item of value.imports) {
    if (!isJsonRecord(item) || typeof item.id !== "string" || typeof item.prompt_name !== "string"
      || !Array.isArray(item.region_ids) || !item.region_ids.every((id: unknown) => typeof id === "string")) throw new Error("Invalid prompt import");
  }
  for (const region of value.regions) {
    if (!isJsonRecord(region) || typeof region.id !== "string" || typeof region.title !== "string"
      || !["goal", "method", "style", "reference", "task", "output", "example"].includes(String(region.kind)) || typeof region.enabled !== "boolean" || typeof region.content !== "string") {
      throw new Error("Invalid prompt region");
    }
  }
  for (const message of value.messages) {
    if (!isJsonRecord(message) || typeof message.id !== "string"
      || !isJsonRecord(message.source) || !["regions", "input", "history"].includes(String(message.source.kind))
      || (message.source.kind === "regions" && (!Array.isArray(message.source.region_ids)
        || !message.source.region_ids.every((id: unknown) => typeof id === "string")))) {
      throw new Error("Invalid prompt message");
    }
    if (message.source.kind === "history" ? message.role !== null : !["system", "user", "assistant"].includes(String(message.role))) {
      throw new Error("Invalid prompt message role");
    }
  }
  return value as unknown as PromptDefinition;
}

export function removePromptRegion(definition: PromptDefinition, id: string): PromptDefinition {
  return {
    ...definition,
    regions: definition.regions.filter((region) => region.id !== id),
    messages: definition.messages.map((message) => message.source.kind === "regions"
      ? { ...message, source: { ...message.source, region_ids: message.source.region_ids.filter((value) => value !== id) } }
      : message).filter((message) => message.source.kind !== "regions" || message.source.region_ids.length > 0),
  };
}

export function addPromptRegion(definition: PromptDefinition, kind: PromptRegionKind, title: string): PromptDefinition {
  const region: PromptRegion = { id: `region-${crypto.randomUUID()}`, kind, title, content: "", enabled: false };
  if (definition.request_kind === "component") return { ...definition, regions: [...definition.regions, region] };
  const instructions = definition.messages.find((message) => message.source.kind === "regions"
    && message.source.region_ids.some((id) => definition.regions.some((region) => region.id === id)));
  const messages = instructions ? definition.messages.map((message) => message.id === instructions.id && message.source.kind === "regions"
    ? { ...message, source: { ...message.source, region_ids: [...message.source.region_ids, region.id] } } : message)
    : [{ id: `message-${crypto.randomUUID()}`, role: definition.request_kind === "chat" ? "system" as const : "user" as const,
      source: { kind: "regions" as const, region_ids: [region.id] } }, ...definition.messages];
  return { ...definition, regions: [...definition.regions, region], messages };
}

export function movePromptRegion(definition: PromptDefinition, id: string, offset: number): PromptDefinition {
  if (definition.request_kind === "component") {
    const regions = [...definition.regions];
    const index = regions.findIndex((region) => region.id === id);
    if (index < 0 || index + offset < 0 || index + offset >= regions.length) return definition;
    [regions[index], regions[index + offset]] = [regions[index + offset], regions[index]];
    return { ...definition, regions };
  }
  const message = definition.messages.find((item) => item.source.kind === "regions" && item.source.region_ids.includes(id));
  if (!message || message.source.kind !== "regions") return definition;
  const ids = [...message.source.region_ids];
  const index = ids.indexOf(id);
  if (index + offset < 0 || index + offset >= ids.length) return definition;
  [ids[index], ids[index + offset]] = [ids[index + offset], ids[index]];
  return { ...definition, messages: definition.messages.map((item) => item.id === message.id
    ? { ...item, source: { kind: "regions", region_ids: ids } } : item) };
}

export function movePromptMessage(definition: PromptDefinition, id: string, offset: number): PromptDefinition {
  const messages = [...definition.messages];
  const index = messages.findIndex((message) => message.id === id);
  if (index < 0 || index + offset < 0 || index + offset >= messages.length) return definition;
  [messages[index], messages[index + offset]] = [messages[index + offset], messages[index]];
  return { ...definition, messages };
}
