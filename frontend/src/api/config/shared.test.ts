import { expect, it } from "vitest";
import { normalizeOptionalProviderConfigId, providerConfigIdOrSystem } from "./shared";
it("preserves explicit system-template selection independently of an omitted account default", () => {
  expect(normalizeOptionalProviderConfigId(undefined, "model", -1)).toBeNull();
  expect(normalizeOptionalProviderConfigId(null, "model", -1)).toBeNull();
  expect(normalizeOptionalProviderConfigId(-1, "model", -1)).toBe(-1);
  expect(normalizeOptionalProviderConfigId("12", "model", -1)).toBe(12);
  for (const value of [0, -2, 1.5, NaN, Number.MAX_SAFE_INTEGER + 1]) {
    expect(() => providerConfigIdOrSystem(value, "model", -1)).toThrow();
  }
});
