import { apiInvoke } from ".";
import { publishModelConfigChange } from "./modelConfigEvents";
import type {
  ConfigScope,
  CreateProviderConnection,
  DeleteModelProvider,
  DeleteProviderConnection,
  ModelProvider,
  ProviderConnectionSummary,
  UpdateProviderConnection,
  SelectSystemModelInput,
  LegacyModelImportInput,
  LegacyModelImportReceipt,
} from "./generated/config";

export { listModelProviderCatalog } from "./providerCatalog";

export async function createModelProvider(input: ModelProvider): Promise<ModelProvider> {
  const result = await apiInvoke<ModelProvider>("admin_create_model_provider", { input });
  publishModelConfigChange("image");
  return result;
}

export async function updateModelProvider(input: ModelProvider): Promise<ModelProvider> {
  const result = await apiInvoke<ModelProvider>("admin_update_model_provider", { input });
  publishModelConfigChange("image");
  return result;
}

export async function deleteModelProvider(input: DeleteModelProvider): Promise<void> {
  await apiInvoke("admin_delete_model_provider", { input });
  publishModelConfigChange("image");
}

export function listProviderConnections(scope: ConfigScope): Promise<ProviderConnectionSummary[]> {
  return apiInvoke("list_provider_connections", { input: { scope } });
}

export function createProviderConnection(input: CreateProviderConnection): Promise<ProviderConnectionSummary> {
  return apiInvoke("create_provider_connection", { input });
}

export async function updateProviderConnection(input: UpdateProviderConnection): Promise<ProviderConnectionSummary> {
  const result = await apiInvoke<ProviderConnectionSummary>("update_provider_connection", { input });
  publishModelConfigChange("image");
  return result;
}

export function deleteProviderConnection(input: DeleteProviderConnection): Promise<void> {
  return apiInvoke("delete_provider_connection", { input });
}

export async function selectSystemModel(input: SelectSystemModelInput): Promise<void> {
  await apiInvoke("select_system_model", { input });
  publishModelConfigChange(input.modality);
}

export function importLegacyModels(input: LegacyModelImportInput): Promise<LegacyModelImportReceipt> {
  return apiInvoke("import_legacy_models", { input });
}
