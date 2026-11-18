import type { CustomOutputContract, PromptOutputDefinition } from "../../../api/generated/host";

export type OutputFieldType = "text" | "number" | "boolean" | "text_list";
export interface OutputFieldDraft {
  id: string;
  name: string;
  description: string;
  type: OutputFieldType;
  required: boolean;
}

export const newOutputField = (): OutputFieldDraft => ({
  id: crypto.randomUUID(), name: "", description: "", type: "text", required: true,
});

export const objectSchema = (value: unknown): Record<string, unknown> =>
  value !== null && typeof value === "object" && !Array.isArray(value)
    ? value as Record<string, unknown> : {};

// Visit schema nodes only: fields named "description" and const/enum payloads are data.
const mapSchema = (raw: unknown, edit: (schema: Record<string, unknown>) => unknown): unknown => {
  if (raw === null || typeof raw !== "object" || Array.isArray(raw)) return raw;
  const schema = Object.fromEntries(Object.entries(raw).map(([key, value]) => {
    if (["properties", "$defs", "definitions", "patternProperties", "dependentSchemas"].includes(key)) {
      return [key, Object.fromEntries(Object.entries(objectSchema(value)).map(([name, child]) => [name, mapSchema(child, edit)]))];
    }
    if (["allOf", "anyOf", "oneOf", "prefixItems"].includes(key) && Array.isArray(value)) {
      return [key, value.map((child) => mapSchema(child, edit))];
    }
    return [key, ["items", "additionalProperties", "not", "if", "then", "else", "contains", "propertyNames", "unevaluatedProperties"].includes(key)
      ? mapSchema(value, edit) : value];
  }));
  return edit(schema);
};

const relocateReferences = (value: unknown, prefix: string): unknown => mapSchema(value, (schema) => {
  const ref = schema.$ref;
  return typeof ref === "string" && (ref === "#" || ref.startsWith("#/")) ? { ...schema, $ref: prefix + ref.slice(1) } : schema;
});

const fieldSchema = (field: OutputFieldDraft): Record<string, unknown> => ({
  ...(field.type === "text_list" ? { type: "array", items: { type: "string" } }
    : { type: field.type === "text" ? "string" : field.type }),
  description: field.description.trim(),
});

export const buildOutputContract = (
  fields: OutputFieldDraft[], definitions: PromptOutputDefinition[], customized = false,
): CustomOutputContract | null => {
  if (fields.length === 0 && !customized) return null;
  if (definitions.length === 0) throw new Error("当前环节的输出由具体任务决定，请使用默认输出或高级设置。");
  const names = new Set(["result"]);
  for (const field of fields) {
    const name = field.name.trim();
    if (!name) throw new Error("请填写每个字段的名称。");
    if (names.has(name)) throw new Error(`字段“${name}”重复或与系统结果重名。`);
    if (!field.description.trim()) throw new Error(`请说明“${name}”需要填写什么。`);
    names.add(name);
  }
  const schemas = definitions.map((definition, index) => relocateReferences(
    definition.schema,
    definitions.length === 1 ? "#/properties/result" : `#/properties/result/anyOf/${index}`,
  ));
  return {
    schema: {
      type: "object",
      properties: Object.fromEntries([
        ["result", schemas.length === 1 ? schemas[0] : { anyOf: schemas }],
        ...fields.map((field) => [field.name.trim(), fieldSchema(field)]),
      ]),
      required: ["result", ...fields.filter((field) => field.required).map((field) => field.name.trim())],
      additionalProperties: false,
    },
    projection: { kind: "path", path: "/result" },
  };
};

const canonical = (value: unknown): string => JSON.stringify(value, (_, item) =>
  item && typeof item === "object" && !Array.isArray(item)
    ? Object.fromEntries(Object.entries(item).sort(([a], [b]) => a.localeCompare(b))) : item,
);

export const contractToSimpleFields = (
  contract: CustomOutputContract | null, definitions: PromptOutputDefinition[],
): OutputFieldDraft[] | null => {
  if (!contract) return [];
  if (contract.projection?.kind !== "path" || contract.projection.path !== "/result") return null;
  const schema = objectSchema(contract.schema);
  const required = Array.isArray(schema.required) ? schema.required : [];
  const fields: OutputFieldDraft[] = [];
  for (const [name, raw] of Object.entries(objectSchema(schema.properties))) {
    if (name === "result") continue;
    const property = objectSchema(raw);
    const type: OutputFieldType | null = property.type === "string" ? "text"
      : property.type === "number" ? "number" : property.type === "boolean" ? "boolean"
        : property.type === "array" && objectSchema(property.items).type === "string" ? "text_list" : null;
    if (!type) return null;
    fields.push({ id: crypto.randomUUID(), name, description: typeof property.description === "string" ? property.description : "",
      type, required: required.includes(name) });
  }
  try {
    return canonical(buildOutputContract(fields, definitions, true)) === canonical(contract) ? fields : null;
  } catch {
    return null;
  }
};

const withoutDescriptions = (value: unknown): unknown => mapSchema(value, (schema) =>
  Object.fromEntries(Object.entries(schema).filter(([key]) => key !== "description")),
);

export const definitionsFromContract = (
  contract: CustomOutputContract | null, definitions: PromptOutputDefinition[],
): PromptOutputDefinition[] => {
  if (!contract || contract.projection?.kind !== "path" || contract.projection.path !== "/result") return definitions;
  const result = objectSchema(objectSchema(contract.schema).properties).result;
  const schemas = definitions.length === 1 ? [result] : objectSchema(result).anyOf;
  if (!Array.isArray(schemas) || schemas.length !== definitions.length) return definitions;
  const restored = schemas.map((schema, index) => {
    const prefix = definitions.length === 1 ? "#/properties/result" : `#/properties/result/anyOf/${index}`;
    return { ...definitions[index], schema: mapSchema(schema, (node) => {
      const ref = node.$ref;
      return typeof ref === "string" && (ref === prefix || ref.startsWith(prefix + "/"))
        ? { ...node, $ref: "#" + ref.slice(prefix.length) } : node;
    }) };
  });
  return restored.every((item, index) => canonical(withoutDescriptions(item.schema)) === canonical(withoutDescriptions(definitions[index].schema)))
    ? restored : definitions;
};

export const sampleForSchema = (raw: unknown, root: unknown = raw, depth = 0): unknown => {
  if (depth > 12) return null;
  const schema = objectSchema(raw);
  if (typeof schema.$ref === "string" && schema.$ref.startsWith("#/")) {
    const target = schema.$ref.slice(2).split("/").reduce<unknown>((value, segment) =>
      Array.isArray(value) ? value[Number(segment)] : objectSchema(value)[segment.replace(/~1/g, "/").replace(/~0/g, "~")], root);
    return sampleForSchema(target, root, depth + 1);
  }
  if ("const" in schema) return schema.const;
  if (Array.isArray(schema.enum)) return schema.enum[0];
  const alternatives = schema.anyOf ?? schema.oneOf;
  if (Array.isArray(alternatives)) return sampleForSchema(alternatives[0], root, depth + 1);
  const type = Array.isArray(schema.type) ? schema.type.find((item) => item !== "null") : schema.type;
  if (type === "object" || schema.properties) {
    return Object.fromEntries(Object.entries(objectSchema(schema.properties)).map(([key, value]) =>
      [key, sampleForSchema(value, root, depth + 1)]));
  }
  if (type === "array") return Array.from({ length: Math.max(1, Math.min(Number(schema.minItems) || 1, 20)) }, () =>
    sampleForSchema(schema.items, root, depth + 1));
  if (type === "boolean") return true;
  if (type === "number" || type === "integer") return typeof schema.minimum === "number" ? Math.max(schema.minimum, 1) : 1;
  if (type === "null") return null;
  return "示例内容";
};
