import { expect, it } from "vitest";
import { rebaseDraft } from "./rebaseDraft";

it("preserves local edits and refreshes unchanged fields without discarding credentials", () => {
  const baseline = { name: "old", address: "old.example", key: "", numbers: { timeout: 20, tokens: 10 } };
  const local = { ...baseline, key: "synthetic-new-key", numbers: { ...baseline.numbers, tokens: 30 } };
  const remote = { ...baseline, name: "renamed", numbers: { ...baseline.numbers, timeout: 60 } };
  expect(rebaseDraft(baseline, local, remote)).toEqual({ conflicting: false, draft: { name: "renamed", address: "old.example", key: "synthetic-new-key", numbers: { timeout: 60, tokens: 30 } } });
  expect(rebaseDraft(baseline, { ...local, name: "local-name" }, remote).conflicting).toBe(true);
  expect(rebaseDraft([1], [1, 2], [1, 3])).toEqual({ draft: [1, 2], conflicting: true });
});
