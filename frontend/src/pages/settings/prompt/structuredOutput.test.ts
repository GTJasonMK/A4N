import { describe, expect, it } from "vitest";
import Ajv2020 from "ajv/dist/2020";
import { buildOutputContract, contractToSimpleFields, definitionsFromContract, newOutputField, sampleForSchema } from "./structuredOutput";

const definition = { name: "test", schema: {
  type: "object", properties: { title: { type: "string", minLength: 1 } }, required: ["title"], additionalProperties: false,
} };
const field = () => ({ ...newOutputField(), name: "评注", description: "说明创作依据" });

describe("guided output contracts", () => {
  it("keeps required business fields and saves supplemental fields outside the business result", () => {
    const contract = buildOutputContract([field()], [definition])!;
    const validate = new Ajv2020().compile(contract.schema as object);
    expect(validate({ result: { title: "标题" }, 评注: "创作依据" })).toBe(true);
    expect(validate({ result: {}, 评注: "创作依据" })).toBe(false);
    expect(contract.projection).toEqual({ kind: "path", path: "/result" });
    expect(contractToSimpleFields(contract, [definition])?.map(({ name, description }) => ({ name, description })))
      .toEqual([{ name: "评注", description: "说明创作依据" }]);
  });
  it("preserves required-field writing instructions through reload without changing constraints", () => {
    const edited = structuredClone(definition);
    Object.assign(edited.schema.properties.title, { description: "标题不超过八个字" });
    const contract = buildOutputContract([], [edited], true)!;
    const restored = definitionsFromContract(contract, [definition]);
    expect(restored).toEqual([edited]);
    expect(contractToSimpleFields(contract, restored)).toEqual([]);
    const restricted = structuredClone(contract);
    (restricted.schema as typeof contract.schema & { properties: { result: { minProperties: number } } }).properties.result.minProperties = 1;
    expect(contractToSimpleFields(restricted, definitionsFromContract(restricted, [definition]))).toBeNull();
  });
  it("relocates references for single and multiple stage schemas and creates valid samples", () => {
    const schema = { type: "object", $defs: { Item: { type: "string", const: "固定" } },
      properties: { title: { $ref: "#/$defs/Item" } }, required: ["title"], additionalProperties: false };
    for (const definitions of [[{ name: "a", schema }], [{ name: "a", schema }, { name: "b", schema }]]) {
      const contract = buildOutputContract([field()], definitions)!;
      const validate = new Ajv2020({ strict: false }).compile(contract.schema as object);
      expect(validate(sampleForSchema(contract.schema))).toBe(true);
      expect(contractToSimpleFields(contract, definitions)).not.toBeNull();
    }
  });
  it("rejects blank, duplicate and reserved names and preserves complex advanced contracts", () => {
    expect(() => buildOutputContract([{ ...field(), name: "" }], [definition])).toThrow();
    expect(() => buildOutputContract([{ ...field(), description: "" }], [definition])).toThrow();
    expect(() => buildOutputContract([field(), field()], [definition])).toThrow();
    expect(() => buildOutputContract([{ ...field(), name: "result" }], [definition])).toThrow();
    const contract = buildOutputContract([field()], [definition])!;
    contract.projection = { kind: "literal", value: { title: "用户指定" } };
    expect(contractToSimpleFields(contract, [definition])).toBeNull();
    expect(definitionsFromContract(contract, [definition])).toEqual([definition]);
  });
  it("treats special field names as data and never mutates Object.prototype", () => {
    const contract = buildOutputContract([{ ...field(), name: "__proto__" }], [definition])!;
    const properties = (contract.schema as { properties: Record<string, unknown> }).properties;
    expect(Object.prototype.hasOwnProperty.call(properties, "__proto__")).toBe(true);
    expect(Object.getPrototypeOf(properties)).toBe(Object.prototype);
  });
  it("does not rewrite literal data or discard a business field named description", () => {
    const literal = { $ref: "#/literal", description: "真实数据" };
    const original = { name: "literal", schema: { type: "object", properties: {
      description: { type: "string" }, payload: { const: literal },
    }, required: ["description", "payload"] } };
    const contract = buildOutputContract([field()], [original])!;
    const wrapped = contract.schema as { properties: { result: typeof original.schema } };
    expect(wrapped.properties.result.properties.payload.const).toEqual(literal);
    (wrapped.properties.result.properties.description as { type: string }).type = "number";
    expect(definitionsFromContract(contract, [original])).toEqual([original]);
    expect(contractToSimpleFields(contract, [original])).toBeNull();
  });
});
