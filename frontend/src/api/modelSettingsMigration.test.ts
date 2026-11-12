import { beforeEach, expect, it, vi } from "vitest";
const state = vi.hoisted(() => ({ storage: new Map<string, string>(), user: 10, session: "session-10", importModels: vi.fn() }));
vi.mock("../utils/portableStorage", () => ({
  readPortableItem: (key: string) => state.storage.get(key) ?? null,
  writePortableItem: async (key: string, value: string) => { state.storage.set(key, value); },
  writePortableItems: async (entries: Record<string, string>) => { for (const [key, value] of Object.entries(entries)) state.storage.set(key, value); },
}));
vi.mock("./providerAccess", () => ({ importLegacyModels: state.importModels }));
vi.mock("./runtime", () => ({ apiBaseUrl: () => "https://account.example.test/api", shouldUseHttpBackend: () => true }));
vi.mock("./authStorage", () => ({ readCurrentUserId: () => state.user, readCurrentSessionId: () => state.session }));
import { normalizeLocalEmbeddingConfig, parseSettings } from "./localRuntimeSettingsValidation";
import { LEGACY_MODEL_SETTINGS_KEY, updateLocalWebFetchConfig } from "./localRuntimeSettings";
import { legacyModelImportInput, migrateAccountModelSettings, readEmbeddingDevicePath } from "./modelSettingsMigration";
import type { LegacyModelImportInput } from "./generated/config";

beforeEach(() => {
  vi.stubGlobal("navigator", {});
  state.storage.clear(); state.user = 10; state.session = "session-10"; state.importModels.mockReset();
  const settings = parseSettings(null);
  settings.embedding = [normalizeLocalEmbeddingConfig({ id: 1, name: "旧本地向量", backend: "local_hash", model: "local-sha256-hash", dimension: 384, batch_size: 100, base_url: null, api_key_encrypted: null, has_api_key: false, local_model_path: "/this-device/models", is_default: true })];
  settings.llm = [{ id: 2, name: "旧文本模型", provider: "openai", base_url: "https://model.example.test/v1", api_key_encrypted: "legacy-test-key", has_api_key: true, model: "test-model", is_default: true, max_concurrent: 1, timeout_secs: 30, max_context_tokens: 8192, max_output_tokens: 1024, agent_protocol: "native_tool_calling", extra_body_json: null, pricing: settings.embedding[0].pricing }];
  settings.default_source.llm = "local";
  settings.embedding[0].local_model_path = "/this-device/models";
  settings.next_id = 3;
  state.storage.set(LEGACY_MODEL_SETTINGS_KEY, JSON.stringify(settings));
  state.importModels.mockImplementation(async (input: LegacyModelImportInput) => ({ source_id: input.source_id, fingerprint: "f".repeat(64), models: input.models.map((model, index) => ({ local_id: model.local_id, modality: model.modality, config_id: 100 + index, connection_id: model.modality === "llm" ? 1 : null })) }));
});

it("converts all models without uploading device paths or mixing connection fields into model parameters", () => {
  const input = legacyModelImportInput(state.storage.get(LEGACY_MODEL_SETTINGS_KEY)!, crypto.randomUUID());
  expect(input.models).toHaveLength(2);
  expect(input.defaults).toContainEqual({ modality: "llm", local_id: 2 });
  expect(input.models.find((model) => model.modality === "llm")).toMatchObject({ backend: "openai", api_key: "legacy-test-key" });
  expect(JSON.stringify(input)).not.toContain("/this-device/models");
  expect(input.models[0].parameters).not.toHaveProperty("api_key_encrypted");
  expect(input.models[0].parameters).not.toHaveProperty("base_url");
});

it("saving fresh device tools does not create or claim a model configuration", async () => {
  state.storage.clear();
  await updateLocalWebFetchConfig({ timeout_secs: 45 });
  await migrateAccountModelSettings(10);
  expect(state.importModels).not.toHaveBeenCalled();
  expect(state.storage.has("a4n:model-settings-import:v1")).toBe(false);
  expect(parseSettings(state.storage.get(LEGACY_MODEL_SETTINGS_KEY)!).embedding).toEqual([]);
});

it("keeps source credentials on failure, retries the same source, and scrubs them only after checking the receipt", async () => {
  const original = state.storage.get(LEGACY_MODEL_SETTINGS_KEY);
  const success = state.importModels.getMockImplementation()!;
  state.importModels.mockRejectedValueOnce(new Error("offline"));
  await expect(migrateAccountModelSettings(10)).rejects.toThrow("offline");
  expect(state.storage.get(LEGACY_MODEL_SETTINGS_KEY)).toBe(original);
  const source = state.importModels.mock.calls[0][0].source_id;
  state.importModels.mockImplementation(success);
  await migrateAccountModelSettings(10);
  expect(state.importModels.mock.calls[1][0].source_id).toBe(source);
  expect(parseSettings(state.storage.get(LEGACY_MODEL_SETTINGS_KEY)!).llm[0].api_key_encrypted).toBeNull();
  expect(readEmbeddingDevicePath(101)).toBe("/this-device/models");
  await migrateAccountModelSettings(10);
  expect(state.importModels).toHaveBeenCalledTimes(2);
});

it("does not send a claimed source to another account or clear data after an account switch", async () => {
  const success = state.importModels.getMockImplementation()!;
  state.importModels.mockImplementation(async (input) => { const receipt = await success(input); state.user = 20; state.session = "session-20"; return receipt; });
  await expect(migrateAccountModelSettings(10)).rejects.toThrow("账号已变化");
  expect(parseSettings(state.storage.get(LEGACY_MODEL_SETTINGS_KEY)!).llm[0].api_key_encrypted).toBe("legacy-test-key");
  await migrateAccountModelSettings(20);
  expect(state.importModels).toHaveBeenCalledTimes(1);
});

it("rejects an incomplete receipt without deleting the source", async () => {
  const original = state.storage.get(LEGACY_MODEL_SETTINGS_KEY);
  state.importModels.mockImplementation(async (input) => ({ source_id: input.source_id, fingerprint: "f".repeat(64), models: [] }));
  await expect(migrateAccountModelSettings(10)).rejects.toThrow("迁移回执");
  expect(state.storage.get(LEGACY_MODEL_SETTINGS_KEY)).toBe(original);
});
