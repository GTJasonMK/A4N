import { isPositiveSafeInteger } from "../utils/numberRange";
import type { ModelModality } from "./generated/config";
import { DEFAULT_LOCAL_WEB_FETCH_CONFIG, normalizeLocalWebFetchConfig, normalizeLocalWebSearchConfig, type LocalWebToolsSettings } from "./localRuntimeSettingsValidation";

interface LegacyModel extends Record<string, unknown> {
  id: number;
  name: string;
  provider?: string;
  backend: string;
  base_url: string | null;
  api_key_encrypted: string | null;
  local_model_path: string | null;
  is_default: boolean;
}
export interface LegacyModelSettings extends Record<string, unknown> {
  llm: LegacyModel[]; image: LegacyModel[]; video: LegacyModel[]; embedding: LegacyModel[];
  system_llm_api_key_encrypted: string | null;
  system_image_api_key_encrypted: string | null;
  system_video_api_key_encrypted: string | null;
  default_source: Record<"llm" | "image" | "video", "system" | "local">;
}

function object(value: unknown, label: string): Record<string, unknown> {
  if (!value || typeof value !== "object" || Array.isArray(value)) throw new Error(`${label} 必须是对象`);
  return value as Record<string, unknown>;
}
function legacyRoot(raw: string): Record<string, unknown> {
  let value: unknown;
  try { value = JSON.parse(raw); } catch { throw new Error("旧本机设置 JSON 无效，原数据已保留"); }
  const root = object(value, "旧本机设置");
  if (root.schema_version !== 1) throw new Error("旧本机设置版本无效");
  return root;
}
function optionalText(value: unknown, label: string): string | null {
  if (value == null) return null;
  if (typeof value !== "string") throw new Error(`${label} 必须为字符串或 null`);
  return value.trim() || null;
}

export function legacyWebToolsSettings(raw: string): LocalWebToolsSettings {
  const root = legacyRoot(raw);
  return {
    schema_version: 2,
    web_search: root.web_search == null ? null : normalizeLocalWebSearchConfig(root.web_search),
    web_fetch: root.web_fetch == null ? { ...DEFAULT_LOCAL_WEB_FETCH_CONFIG } : normalizeLocalWebFetchConfig(root.web_fetch),
  };
}

export function parseLegacyModelSettings(raw: string): LegacyModelSettings {
  const root = legacyRoot(raw);
  const sources = object(root.default_source, "旧默认模型选择");
  const settings = { ...root } as LegacyModelSettings;
  settings.default_source = {} as LegacyModelSettings["default_source"];
  for (const kind of ["llm", "image", "video", "embedding"] as ModelModality[]) {
    const models = root[kind];
    if (!Array.isArray(models)) throw new Error(`旧 ${kind} 配置必须是数组`);
    const ids = new Set<number>();
    settings[kind] = models.map((value) => {
      const model = object(value, `旧 ${kind} 模型`);
      const backend = model[kind === "llm" ? "provider" : "backend"];
      if (!isPositiveSafeInteger(model.id) || ids.has(model.id) || typeof model.is_default !== "boolean"
        || typeof model.name !== "string" || !model.name.trim()
        || typeof backend !== "string" || !backend.trim()) throw new Error(`旧 ${kind} 模型身份无效`);
      ids.add(model.id);
      return {
        ...model, id: model.id, name: model.name, is_default: model.is_default, backend: backend.trim(),
        base_url: optionalText(model.base_url, "旧模型地址"),
        api_key_encrypted: optionalText(model.api_key_encrypted, "旧模型密钥"),
        local_model_path: optionalText(model.local_model_path, "旧设备模型路径"),
      } as LegacyModel;
    });
    const defaults = settings[kind].filter((model) => model.is_default).length;
    if (defaults > 1 || settings[kind].length > 0 && (kind === "embedding" || sources[kind] === "local") && defaults !== 1) throw new Error(`旧 ${kind} 默认配置无效`);
    if (kind !== "embedding") {
      if (sources[kind] !== "system" && sources[kind] !== "local" || sources[kind] === "local" && settings[kind].length === 0) throw new Error(`旧 ${kind} 默认来源无效`);
      settings.default_source[kind] = sources[kind];
      settings[`system_${kind}_api_key_encrypted`] = optionalText(root[`system_${kind}_api_key_encrypted`], "旧系统模板密钥");
    }
  }
  return settings;
}
