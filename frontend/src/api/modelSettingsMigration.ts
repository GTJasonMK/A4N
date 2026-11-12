import { readPortableItem, writePortableItems } from "../utils/portableStorage";
import { parseLegacyModelSettings } from "./legacyRuntimeSettings";
import { LEGACY_MODEL_SETTINGS_KEY } from "../utils/portableStorageKeys";
import { isPositiveSafeInteger } from "../utils/numberRange";
import { sha256Json } from "../utils/contentHash";
import { importLegacyModels } from "./providerAccess";
import { readCurrentSessionId, readCurrentUserId } from "./authStorage";
import type { LegacyModelImportInput, LegacyModelImportReceipt, ModelModality } from "./generated/config";
import { EMBEDDING_DEVICE_BINDINGS_KEY as DEVICE_BINDINGS_KEY, modelSettingsEndpoint as endpoint, readEmbeddingDeviceBindings } from "./embeddingDeviceSettings";

const STATE_KEY = "a4n:model-settings-import:v1";
interface ImportState {
  owner_user_id: number;
  endpoint: string;
  source_id: string;
  receipt: LegacyModelImportReceipt | null;
}

export function legacyModelImportInput(raw: string, sourceId: string): LegacyModelImportInput {
  const settings = parseLegacyModelSettings(raw);
  const input: LegacyModelImportInput = { source_id: sourceId, models: [], defaults: [], system_keys: [] };
  const skipped = new Set(["id", "is_default", "provider", "backend", "base_url", "has_api_key", "api_key_encrypted", "local_model_path"]);
  for (const kind of ["llm", "image", "video", "embedding"] as const) {
    for (const model of settings[kind]) {
      const parameters = Object.fromEntries(Object.entries(model).filter(([key]) => !skipped.has(key)));
      input.models.push({
        local_id: model.id, modality: kind,
        backend: model.backend,
        base_url: model.base_url || null, api_key: model.api_key_encrypted || null,
        parameters,
      });
      if (model.is_default && (kind === "embedding" || settings.default_source[kind] === "local")) {
        input.defaults.push({ modality: kind, local_id: model.id });
      }
    }
    if (kind !== "embedding") {
      const key = settings[`system_${kind}_api_key_encrypted`];
      if (key) {
        input.system_keys.push({ modality: kind, api_key: key });
        if (settings.default_source[kind] === "system") input.defaults.push({ modality: kind, local_id: -1 });
      }
    }
  }
  return input;
}

async function migrate(userId: number): Promise<void> {
  const raw = readPortableItem(LEGACY_MODEL_SETTINGS_KEY);
  if (!raw) return;
  const server = endpoint();
  const session = readCurrentSessionId();
  const savedState = readPortableItem(STATE_KEY);
  const state: ImportState = savedState ? JSON.parse(savedState) : {
    owner_user_id: userId, endpoint: server, source_id: crypto.randomUUID(), receipt: null,
  };
  if (state.owner_user_id !== userId || state.endpoint !== server || state.receipt) return;
  if (typeof state.source_id !== "string" || !state.source_id) throw new Error("本机模型迁移状态无效");
  const input = legacyModelImportInput(raw, state.source_id);
  if (input.models.length === 0 && input.system_keys.length === 0) return;
  if (!savedState) await writePortableItems({ [STATE_KEY]: JSON.stringify(state) });
  const fingerprint = await sha256Json(input);
  if (!fingerprint) throw new Error("无法计算迁移指纹，原数据已保留");
  const receipt = await importLegacyModels(input);
  if (readCurrentSessionId() !== session || readCurrentUserId() !== userId || endpoint() !== server) throw new Error("账号已变化，迁移成果已保存，请返回原账号完成本机清理");
  const sources = new Set(input.models.map((model) => `${model.modality}:${model.local_id}`));
  const targets = new Set<string>();
  if (!receipt || receipt.source_id !== state.source_id || receipt.fingerprint !== fingerprint || !Array.isArray(receipt.models)
    || receipt.models.length !== input.models.length || receipt.models.some((model) => {
      if (!model) return true;
      const key = `${model.modality}:${model.config_id}`;
      if (!isPositiveSafeInteger(model.config_id) || model.connection_id !== null && !isPositiveSafeInteger(model.connection_id)
        || targets.has(key) || !sources.delete(`${model.modality}:${model.local_id}`)) return true;
      targets.add(key);
      return false;
    })) {
    throw new Error("迁移回执与本机配置不一致，原数据已保留");
  }
  if (readPortableItem(LEGACY_MODEL_SETTINGS_KEY) !== raw) throw new Error("迁移期间本机设置已变化，原数据已保留");
  const settings = parseLegacyModelSettings(raw);
  const bindings = readEmbeddingDeviceBindings();
  for (const result of receipt.models) {
    if (result.modality === "embedding") {
      const path = settings.embedding.find((config) => config.id === result.local_id)?.local_model_path;
      if (path) bindings[JSON.stringify([server, userId, result.config_id])] = path;
    }
  }
  for (const kind of ["llm", "image", "video", "embedding"] as ModelModality[]) {
    for (const config of settings[kind]) config.api_key_encrypted = null;
  }
  settings.system_llm_api_key_encrypted = null;
  settings.system_image_api_key_encrypted = null;
  settings.system_video_api_key_encrypted = null;
  await writePortableItems({
    [STATE_KEY]: JSON.stringify({ ...state, receipt }),
    [LEGACY_MODEL_SETTINGS_KEY]: JSON.stringify(settings),
    [DEVICE_BINDINGS_KEY]: JSON.stringify(bindings),
  });
}

let pending: Promise<void> = Promise.resolve();
export function migrateAccountModelSettings(userId: number): Promise<void> {
  const run = async () => {
    if (navigator.locks) await navigator.locks.request("a4n:model-settings-import", async () => { await migrate(userId); });
    else await migrate(userId);
  };
  const result = pending.then(run, run);
  pending = result.catch(() => undefined);
  return result;
}
