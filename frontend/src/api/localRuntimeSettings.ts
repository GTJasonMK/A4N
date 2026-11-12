import { readPortableItem, writePortableItem, writePortableItems } from "../utils/portableStorage";
import { EMBEDDING_DEVICE_BINDINGS_KEY, embeddingDeviceBackup, importedEmbeddingDeviceBindings } from "./embeddingDeviceSettings";
import { DEFAULT_LOCAL_WEB_SEARCH_CONFIG, normalizeLocalWebFetchConfig, normalizeLocalWebSearchConfig, parseSettings, type LocalRuntimeSettings, type LocalWebFetchConfig, type LocalWebSearchConfig, type LocalWebSearchConfigInput, type LocalWebSearchConfigSummary } from "./localRuntimeSettingsValidation";
export type { LocalWebFetchConfig, LocalWebSearchConfig, LocalWebSearchConfigInput, LocalWebSearchConfigSummary } from "./localRuntimeSettingsValidation";

export const LEGACY_MODEL_SETTINGS_KEY = "a4n:local-runtime-settings:v1";
const STORE_KEY = LEGACY_MODEL_SETTINGS_KEY;
function readLocalRuntimeSettings(): LocalRuntimeSettings {
  return parseSettings(readPortableItem(STORE_KEY));
}

async function writeLocalRuntimeSettings(
  settings: LocalRuntimeSettings,
): Promise<LocalRuntimeSettings> {
  await writePortableItem(STORE_KEY, JSON.stringify(settings));
  return settings;
}

let settingsWrite: Promise<unknown> = Promise.resolve();

function serializeSettingsWrite<T>(commit: () => Promise<T>): Promise<T> {
  const result = settingsWrite.then(commit, commit);
  settingsWrite = result;
  return result;
}

function mutateSettings<T>(mutator: (settings: LocalRuntimeSettings) => T): Promise<T> {
  return serializeSettingsWrite(async () => {
    const settings = readLocalRuntimeSettings();
    const result = mutator(settings);
    await writeLocalRuntimeSettings(settings);
    return result;
  });
}

export function exportLocalRuntimeSettingsJson(): string {
  const settings = readLocalRuntimeSettings();
  return JSON.stringify({ schema_version: 2, web_search: settings.web_search, web_fetch: settings.web_fetch, embedding_device_bindings: embeddingDeviceBackup() }, null, 2);
}

export async function importLocalRuntimeSettingsJson(settingsJson: string): Promise<void> {
  const incoming: unknown = JSON.parse(settingsJson);
  if (!incoming || typeof incoming !== "object" || Array.isArray(incoming)) throw new Error("本机工具备份必须是对象");
  const input = incoming as Record<string, unknown>;
  if (input.schema_version !== 2 || Object.keys(input).some((key) => !["schema_version", "web_search", "web_fetch", "embedding_device_bindings"].includes(key))) throw new Error("本机工具备份格式无效，模型配置请通过账号迁移导入");
  const search = input.web_search === null ? null : normalizeLocalWebSearchConfig(input.web_search);
  const fetch = normalizeLocalWebFetchConfig(input.web_fetch);
  const bindings = importedEmbeddingDeviceBindings(input.embedding_device_bindings);
  return serializeSettingsWrite(async () => {
    const settings = readLocalRuntimeSettings();
    settings.web_search = search; settings.web_fetch = fetch;
    await writePortableItems({ [STORE_KEY]: JSON.stringify(settings), [EMBEDDING_DEVICE_BINDINGS_KEY]: JSON.stringify(bindings) });
  });
}


export function getLocalWebSearchConfig(): LocalWebSearchConfig | null {
  return readLocalRuntimeSettings().web_search;
}

export function getLocalWebSearchConfigSummary(): LocalWebSearchConfigSummary {
  const config = getLocalWebSearchConfig();
  const normalized =
    config ?? normalizeLocalWebSearchConfig(DEFAULT_LOCAL_WEB_SEARCH_CONFIG);
  return webSearchSummary(normalized);
}

export function updateLocalWebSearchConfig(
  input: LocalWebSearchConfigInput,
): Promise<LocalWebSearchConfigSummary> {
  return mutateSettings((settings) => {
    const normalized = nextWebSearchConfig(settings.web_search, input);
    settings.web_search = normalized;
    return webSearchSummary(normalized);
  });
}

function nextWebSearchConfig(current: LocalWebSearchConfig | null, input: LocalWebSearchConfigInput): LocalWebSearchConfig {
  return normalizeLocalWebSearchConfig({
    ...input,
    api_key_encrypted: input.api_key_encrypted === undefined
      ? current?.api_key_encrypted ?? null
      : input.api_key_encrypted?.trim() || null,
  });
}

export function updateLocalWebToolsConfig(
  search: LocalWebSearchConfigInput,
  fetch: LocalWebFetchConfig,
): Promise<{ search: LocalWebSearchConfigSummary; fetch: LocalWebFetchConfig }> {
  return mutateSettings((settings) => {
    const nextSearch = nextWebSearchConfig(settings.web_search, search);
    const nextFetch = normalizeLocalWebFetchConfig(fetch);
    settings.web_search = nextSearch;
    settings.web_fetch = nextFetch;
    return { search: webSearchSummary(nextSearch), fetch: nextFetch };
  });
}

export function getLocalWebFetchConfig(): LocalWebFetchConfig {
  return readLocalRuntimeSettings().web_fetch;
}

export function updateLocalWebFetchConfig(
  input: Partial<LocalWebFetchConfig>,
): Promise<LocalWebFetchConfig> {
  return mutateSettings((settings) => {
    settings.web_fetch = normalizeLocalWebFetchConfig({
      ...settings.web_fetch,
      ...input,
    });
    return settings.web_fetch;
  });
}

function webSearchSummary(
  config: LocalWebSearchConfig,
): LocalWebSearchConfigSummary {
  return {
    protocol: config.protocol,
    provider: config.provider,
    base_url: config.base_url,
    has_api_key: config.has_api_key,
    model: config.model,
    max_results: config.max_results,
    max_uses: config.max_uses,
    max_tokens: config.max_tokens,
    timeout_secs: config.timeout_secs,
  };
}
