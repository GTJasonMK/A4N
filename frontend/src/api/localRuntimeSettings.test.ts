import { beforeEach, expect, it, vi } from "vitest";
const storage = vi.hoisted(() => ({ values: new Map<string, string>() }));
vi.mock("./runtime", () => ({ apiBaseUrl: () => "http://fixture.test/api", shouldUseHttpBackend: () => false }));
vi.mock("../utils/portableStorage", () => ({
  readPortableItem: (key: string) => storage.values.get(key) ?? null,
  writePortableItem: async (key: string, value: string) => { storage.values.set(key, value); },
  writePortableItems: async (items: Record<string, string>) => { for (const [key, value] of Object.entries(items)) storage.values.set(key, value); },
}));
import { exportLocalRuntimeSettingsJson, importLocalRuntimeSettingsJson, getLocalWebFetchConfig, getLocalWebSearchConfigSummary, getLocalWebSearchConfig, updateLocalWebSearchConfig, updateLocalWebToolsConfig } from "./localRuntimeSettings";
import { normalizeLocalEmbeddingConfig, parseSettings } from "./localRuntimeSettingsValidation";
beforeEach(() => { storage.values.clear(); });
const search = { protocol: "tavily", provider: "tavily", base_url: "https://api.tavily.com", model: "search", max_results: 6, max_uses: 5, max_tokens: 4096, timeout_secs: 60 };
it("commits web tools only after both inputs validate", async () => {
  await expect(updateLocalWebToolsConfig(search, { ...getLocalWebFetchConfig(), max_response_bytes: 0 })).rejects.toThrow("max_response_bytes");
  expect(storage.values.size).toBe(0);
  await updateLocalWebToolsConfig(search, getLocalWebFetchConfig());
  expect(getLocalWebSearchConfigSummary().max_results).toBe(6);
});
it("keeps device search keys out of summaries and preserves omitted keys", async () => {
  await updateLocalWebSearchConfig({ ...search, api_key_encrypted: "device-search-key" });
  expect(JSON.stringify(getLocalWebSearchConfigSummary())).not.toContain("device-search-key");
  await updateLocalWebSearchConfig({ ...search, max_results: 7 });
  expect(getLocalWebSearchConfig()?.api_key_encrypted).toBe("device-search-key");
  await updateLocalWebSearchConfig({ ...search, api_key_encrypted: null });
  expect(getLocalWebSearchConfig()?.api_key_encrypted).toBeNull();
});
it("exports tools and scoped paths without turning device import into model configuration", async () => {
  const settings = parseSettings(null);
  settings.embedding = [normalizeLocalEmbeddingConfig({ id: 1, name: "旧本地向量", backend: "local_hash", model: "local-sha256-hash", dimension: 384, batch_size: 100, base_url: null, api_key_encrypted: null, has_api_key: false, local_model_path: "/device/models", is_default: true })];
  settings.next_id = 2;
  storage.values.set("a4n:local-runtime-settings:v1", JSON.stringify(settings));
  storage.values.set("a4n:embedding-device-bindings:v1", JSON.stringify({ '["local_tauri",null,7]': "/device/models", '["local_tauri",2,9]': "/other-account/models" }));
  const raw = exportLocalRuntimeSettingsJson();
  const backup = JSON.parse(raw);
  expect(backup.embedding).toBeUndefined();
  expect(backup.embedding_device_bindings.paths).toEqual({ "7": "/device/models" });
  expect(raw).not.toContain("/other-account/models");
  await importLocalRuntimeSettingsJson(raw);
  await expect(importLocalRuntimeSettingsJson(JSON.stringify(settings))).rejects.toThrow("账号迁移");
  expect(parseSettings(storage.values.get("a4n:local-runtime-settings:v1")!).embedding[0].local_model_path).toBe("/device/models");
  backup.embedding_device_bindings.owner_user_id = 999;
  await expect(importLocalRuntimeSettingsJson(JSON.stringify(backup))).rejects.toThrow("其他账号");
});
it("rejects malformed backups without replacing saved device settings", async () => {
  const raw = exportLocalRuntimeSettingsJson();
  await importLocalRuntimeSettingsJson(raw);
  const payload = JSON.parse(raw);
  payload.web_fetch.max_response_bytes = 0;
  const before = storage.values.get("a4n:local-runtime-settings:v1");
  await expect(importLocalRuntimeSettingsJson(JSON.stringify(payload))).rejects.toThrow("max_response_bytes");
  expect(storage.values.get("a4n:local-runtime-settings:v1")).toBe(before);
  expect(() => parseSettings("{broken")).toThrow("JSON");
  await expect(importLocalRuntimeSettingsJson(JSON.stringify({ ...JSON.parse(raw), unexpected: true }))).rejects.toThrow();
});
