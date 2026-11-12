import { apiInvoke } from ".";
import type {
  ConfigScope, ModelModality, CreateLlmInput, ImageConfigInput, VideoConfigInput,
  CreateEmbeddingInput, LlmConfigSummary, ImageConfigSummary, VideoConfigSummary,
  EmbeddingConfigSummary, ModelDiscoveryInput, ModelDiscoveryResult,
} from "./generated/config";
import type { ModelRequestPreview } from "./requestPreview";
import { publishModelConfigChange } from "./modelConfigEvents";

export interface ModelInputs {
  llm: CreateLlmInput;
  image: ImageConfigInput;
  video: VideoConfigInput;
  embedding: CreateEmbeddingInput;
}
export interface ModelSummaries {
  llm: LlmConfigSummary;
  image: ImageConfigSummary;
  video: VideoConfigSummary;
  embedding: EmbeddingConfigSummary;
}

const commands = {
  llm: { list: "list_llm_config", create: "create_llm_config", update: "update_llm_config", remove: "delete_llm_config", select: "set_default_llm_config" },
  image: { list: "list_image_configs", create: "add_image_config", update: "update_image_config", remove: "remove_image_config", select: "set_default_image_config" },
  video: { list: "list_video_configs", create: "add_video_config", update: "update_video_config", remove: "remove_video_config", select: "set_default_video_config" },
  embedding: { list: "list_embedding_config", create: "create_embedding_config", update: "update_embedding_config", remove: "delete_embedding_config", select: "set_default_embedding_config" },
} as const;

export function listModelConfigs<K extends ModelModality>(kind: K, scope: ConfigScope = "personal"): Promise<ModelSummaries[K][]> {
  return apiInvoke(commands[kind].list, { scope });
}
export async function createModelConfig<K extends ModelModality>(kind: K, config: ModelInputs[K]): Promise<ModelSummaries[K]> {
  const result = await apiInvoke<ModelSummaries[K]>(commands[kind].create, { input: config });
  publishModelConfigChange(kind);
  return result;
}
export async function updateModelConfig<K extends ModelModality>(kind: K, configId: number, revision: number, config: ModelInputs[K]): Promise<ModelSummaries[K]> {
  const result = await apiInvoke<ModelSummaries[K]>(commands[kind].update, { configId, input: { expected_revision: revision, config } });
  publishModelConfigChange(kind);
  return result;
}
export async function deleteModelConfig(kind: ModelModality, configId: number, scope: ConfigScope = "personal"): Promise<void> {
  await apiInvoke(commands[kind].remove, { configId, scope });
  publishModelConfigChange(kind);
}
export async function selectModelConfig(kind: ModelModality, configId: number, scope: ConfigScope = "personal"): Promise<void> {
  await apiInvoke(commands[kind].select, { configId, scope });
  publishModelConfigChange(kind);
}
export function testModelConfig(kind: Exclude<ModelModality, "video">, configId: number, scope: ConfigScope = "personal"): Promise<void> {
  const command = { llm: "test_llm_config", image: "test_image_config", embedding: "test_embedding_config" } as const;
  return apiInvoke(command[kind], { configId, scope });
}
export function previewModelTest(kind: Exclude<ModelModality, "video">, configId: number, scope: ConfigScope = "personal"): Promise<ModelRequestPreview> {
  const command = { llm: "preview_test_llm_config_request", image: "preview_test_image_config_request", embedding: "preview_test_embedding_config_request" } as const;
  return apiInvoke(command[kind], { configId, scope });
}
export function discoverConnectionModels(kind: Exclude<ModelModality, "embedding">, input: ModelDiscoveryInput): Promise<ModelDiscoveryResult> {
  const command = { llm: "detect_llm_config_models", image: "detect_image_config_models", video: "detect_video_config_models" } as const;
  return apiInvoke(command[kind], { input });
}
