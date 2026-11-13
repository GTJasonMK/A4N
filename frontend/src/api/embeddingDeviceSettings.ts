import { readPortableItem, writePortableItems } from "../utils/portableStorage";
import { apiBaseUrl, shouldUseHttpBackend } from "./runtime";
import { readCurrentUserId } from "./authStorage";

export const EMBEDDING_DEVICE_BINDINGS_KEY = "a4n:embedding-device-bindings:v1";
export const modelSettingsEndpoint = () => shouldUseHttpBackend() ? apiBaseUrl() : "local_tauri";
export interface EmbeddingDeviceBackup { endpoint: string; owner_user_id: number | null; paths: Record<string, string> }

export function readEmbeddingDeviceBindings(): Record<string, string> {
  const value: unknown = JSON.parse(readPortableItem(EMBEDDING_DEVICE_BINDINGS_KEY) ?? "{}");
  if (!value || typeof value !== "object" || Array.isArray(value) || Object.values(value).some((path) => typeof path !== "string")) throw new Error("本机模型路径设置格式无效");
  return value as Record<string, string>;
}

export function readEmbeddingDevicePath(configId: number): string | null {
  return readEmbeddingDeviceBindings()[JSON.stringify([modelSettingsEndpoint(), readCurrentUserId(), configId])] ?? null;
}

export async function saveEmbeddingDevicePath(configId: number, path: string): Promise<void> {
  if (!Number.isSafeInteger(configId) || configId <= 0) throw new Error("模型配置 ID 无效");
  const bindings = readEmbeddingDeviceBindings();
  const key = JSON.stringify([modelSettingsEndpoint(), readCurrentUserId(), configId]);
  if (path.trim()) bindings[key] = path.trim(); else delete bindings[key];
  await writePortableItems({ [EMBEDDING_DEVICE_BINDINGS_KEY]: JSON.stringify(bindings) });
}

export function embeddingDeviceBackup(): EmbeddingDeviceBackup {
  const endpoint = modelSettingsEndpoint(), owner_user_id = readCurrentUserId();
  const paths: Record<string, string> = {};
  for (const [key, path] of Object.entries(readEmbeddingDeviceBindings())) {
    const identity: unknown = JSON.parse(key);
    if (!Array.isArray(identity) || identity.length !== 3 || typeof identity[0] !== "string" || !Number.isSafeInteger(identity[2]) || identity[2] <= 0) throw new Error("本机模型路径身份无效");
    if (identity[0] === endpoint && identity[1] === owner_user_id) paths[String(identity[2])] = path;
  }
  return { endpoint, owner_user_id, paths };
}

export function importedEmbeddingDeviceBindings(value: unknown): Record<string, string> {
  if (!value || typeof value !== "object" || Array.isArray(value)) throw new Error("本机路径备份无效");
  const backup = value as Record<string, unknown>;
  if (Object.keys(backup).some((key) => !["endpoint", "owner_user_id", "paths"].includes(key)) || typeof backup.endpoint !== "string" || backup.owner_user_id !== null && (typeof backup.owner_user_id !== "number" || !Number.isSafeInteger(backup.owner_user_id) || backup.owner_user_id <= 0) || !backup.paths || typeof backup.paths !== "object" || Array.isArray(backup.paths)) throw new Error("本机路径备份身份无效");
  const bindings = readEmbeddingDeviceBindings();
  const entries = Object.entries(backup.paths);
  if (entries.length && (backup.endpoint !== modelSettingsEndpoint() || backup.owner_user_id !== readCurrentUserId())) throw new Error("本机模型路径备份属于其他账号或服务器");
  for (const [id, path] of entries) {
    if (!/^[1-9]\d*$/.test(id) || !Number.isSafeInteger(Number(id)) || typeof path !== "string" || !path.trim()) throw new Error("本机模型路径或配置 ID 无效");
    bindings[JSON.stringify([backup.endpoint, backup.owner_user_id, Number(id)])] = path;
  }
  return bindings;
}
