import { expect, it, vi } from "vitest";
vi.mock("../utils/runtimeMode", () => ({ usesLocalRuntimeSettings: () => true, workspaceContext: () => ({ frontendKind: "web", backendKind: "remote_http", executionLocation: "server" }) }));
vi.mock("./localRuntimeSettings", () => ({
  getLocalWebSearchConfig: () => ({ protocol: "tavily", provider: "tavily", base_url: "https://api.tavily.com", api_key_encrypted: "device-search-key", has_api_key: true, model: "search", max_results: 5, max_uses: 1, max_tokens: 2048, timeout_secs: 30 }),
  getLocalWebFetchConfig: () => ({ enabled: true, timeout_secs: 30, max_redirects: 5, max_response_bytes: 5000000, max_body_chars: 100000, max_output_chars: 200000 }),
}));
import { buildRuntimeConfigSnapshot, withRuntimeConfigSnapshot } from "./runtimeConfigSnapshot";
it("sends only device web tools and client context", () => {
  const snapshot = buildRuntimeConfigSnapshot()!;
  expect(Object.keys(snapshot).sort()).toEqual(["client_context", "schema_version", "web_fetch", "web_search"]);
  expect(snapshot.schema_version).toBe(3);
  expect(snapshot.web_search?.api_key_encrypted).toBe("device-search-key");
  expect(JSON.stringify(snapshot)).not.toContain("has_api_key");
  expect(buildRuntimeConfigSnapshot(false)?.web_search?.api_key_encrypted).toBeNull();
});
it("keeps model connectivity calls free of local snapshots and keys", () => {
  const args = { configId: 2, scope: "personal" };
  expect(withRuntimeConfigSnapshot("test_llm_config", args)).toBe(args);
  expect(withRuntimeConfigSnapshot("preview_test_image_config_request", args)).toBe(args);
});
