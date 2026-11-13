import { isSafeInteger } from "../utils/numberRange";

interface LocalWebSearchConfigFields {
  protocol: string; provider: string; base_url: string; model: string;
  max_results: number; max_uses: number; max_tokens: number; timeout_secs: number;
}
export interface LocalWebSearchConfigSummary extends LocalWebSearchConfigFields { has_api_key: boolean }
export interface LocalWebSearchConfig extends LocalWebSearchConfigSummary { api_key_encrypted: string | null }
export interface LocalWebSearchConfigInput extends LocalWebSearchConfigFields { api_key_encrypted?: string | null }
export interface LocalWebFetchConfig {
  enabled: boolean; timeout_secs: number; max_redirects: number;
  max_response_bytes: number; max_body_chars: number; max_output_chars: number;
}
export interface LocalWebToolsSettings {
  schema_version: 2;
  web_search: LocalWebSearchConfig | null;
  web_fetch: LocalWebFetchConfig;
}

export const DEFAULT_LOCAL_WEB_SEARCH_CONFIG: Omit<LocalWebSearchConfig, "has_api_key"> = {
  protocol: "anthropic", provider: "deepseek-official", base_url: "https://api.deepseek.com/anthropic/v1",
  api_key_encrypted: null, model: "deepseek-v4-flash", max_results: 5, max_uses: 5, max_tokens: 4096, timeout_secs: 60,
};
export const DEFAULT_LOCAL_WEB_FETCH_CONFIG: LocalWebFetchConfig = {
  enabled: true, timeout_secs: 30, max_redirects: 5,
  max_response_bytes: 5_000_000, max_body_chars: 100_000, max_output_chars: 200_000,
};

export function defaultWebToolsSettings(): LocalWebToolsSettings {
  return { schema_version: 2, web_search: null, web_fetch: { ...DEFAULT_LOCAL_WEB_FETCH_CONFIG } };
}

export function parseWebToolsSettings(raw: string | null): LocalWebToolsSettings {
  if (raw === null) return defaultWebToolsSettings();
  let value: unknown;
  try { value = JSON.parse(raw); } catch { throw new Error("本机联网工具设置 JSON 无效"); }
  const settings = object(value, "本机联网工具设置");
  if (settings.schema_version !== 2 || Object.keys(settings).some((key) => !["schema_version", "web_search", "web_fetch"].includes(key))) {
    throw new Error("本机联网工具设置格式无效");
  }
  return {
    schema_version: 2,
    web_search: settings.web_search === null ? null : normalizeLocalWebSearchConfig(settings.web_search),
    web_fetch: normalizeLocalWebFetchConfig(settings.web_fetch),
  };
}

function object(value: unknown, label: string): Record<string, unknown> {
  if (!value || typeof value !== "object" || Array.isArray(value)) throw new Error(`${label} 必须是对象`);
  return value as Record<string, unknown>;
}
function text(value: unknown, label: string): string {
  if (typeof value !== "string" || !value.trim()) throw new Error(`${label} 必须是非空字符串`);
  return value.trim();
}
function integer(value: unknown, label: string, min: number, max: number): number {
  if (!isSafeInteger(value) || value < min || value > max) throw new Error(`${label} 必须在 ${min}-${max} 之间`);
  return value;
}

export function normalizeLocalWebSearchConfig(value: unknown): LocalWebSearchConfig {
  const item = object(value, "本机联网搜索配置");
  if (item.api_key_encrypted != null && typeof item.api_key_encrypted !== "string") throw new Error("本机联网搜索配置 api_key_encrypted 必须为字符串或 null");
  const key = typeof item.api_key_encrypted === "string" ? item.api_key_encrypted.trim() || null : null;
  const protocol = text(item.protocol, "本机联网搜索配置 protocol");
  if (!["anthropic", "openai_responses", "tavily", "brave", "serper", "bing"].includes(protocol)) throw new Error("本机联网搜索协议不受支持");
  return {
    protocol, provider: text(item.provider, "本机联网搜索配置 provider"),
    base_url: text(item.base_url, "本机联网搜索配置 base_url"), model: text(item.model, "本机联网搜索配置 model"),
    api_key_encrypted: key, has_api_key: Boolean(key),
    max_results: integer(item.max_results, "本机联网搜索配置 max_results", 1, 20),
    max_uses: integer(item.max_uses, "本机联网搜索配置 max_uses", 1, 20),
    max_tokens: integer(item.max_tokens, "本机联网搜索配置 max_tokens", 1, 32768),
    timeout_secs: integer(item.timeout_secs, "本机联网搜索配置 timeout_secs", 1, 300),
  };
}

export function normalizeLocalWebFetchConfig(value: unknown): LocalWebFetchConfig {
  const item = object(value, "本机网页读取配置");
  if (typeof item.enabled !== "boolean") throw new Error("本机网页读取配置 enabled 必须为布尔值");
  return {
    enabled: item.enabled, timeout_secs: integer(item.timeout_secs, "本机网页读取配置 timeout_secs", 1, 300),
    max_redirects: integer(item.max_redirects, "本机网页读取配置 max_redirects", 0, 10),
    max_response_bytes: integer(item.max_response_bytes, "本机网页读取配置 max_response_bytes", 1, 10_000_000),
    max_body_chars: integer(item.max_body_chars, "本机网页读取配置 max_body_chars", 1, 200_000),
    max_output_chars: integer(item.max_output_chars, "本机网页读取配置 max_output_chars", 1, 200_000),
  };
}
