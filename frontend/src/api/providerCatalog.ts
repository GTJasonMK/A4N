import { apiInvoke } from ".";
import type { ModelProviderCatalog } from "./generated/config";

export function listModelProviderCatalog(): Promise<ModelProviderCatalog> {
  return apiInvoke<ModelProviderCatalog>("list_model_provider_catalog");
}

export function assertCatalogProvider(
  providerId: string,
  serviceId: string,
  catalog: ModelProviderCatalog,
): void {
  const provider = catalog.providers.find((provider) => provider.id === providerId);
  if (!provider?.enabled || !provider.services.some((service) => service.id === serviceId && service.enabled)) {
    throw new Error(`接入服务不可用：${providerId}/${serviceId}`);
  }
}
