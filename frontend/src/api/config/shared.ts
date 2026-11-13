import { idNum, integerNum, type ApiId } from "../shared";

export function providerConfigIdOrSystem(configId: ApiId, label: string, systemConfigId: number): number {
  const value = integerNum(configId, label);
  return value === systemConfigId ? value : idNum(value, label);
}
export function normalizeOptionalProviderConfigId(configId: ApiId | null | undefined, label: string, systemConfigId: number): number | null {
  return configId == null ? null : providerConfigIdOrSystem(configId, label, systemConfigId);
}
