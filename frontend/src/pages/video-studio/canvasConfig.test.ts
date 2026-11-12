import { expect, it } from "vitest";
import { modelConfigId } from "./canvasConfig";

it("accepts system templates and personal model IDs without accepting other negative or fractional IDs", () => {
  expect(modelConfigId(-1)).toBe(-1);
  expect(modelConfigId(7)).toBe(7);
  for (const value of [0, -2, 1.5, NaN, Infinity, Number.MAX_SAFE_INTEGER + 1, null, undefined, "7"]) {
    expect(modelConfigId(value)).toBeNull();
  }
});
