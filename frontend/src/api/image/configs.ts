import type { ImageConfigInput, UpdateImageConfigInput } from "./types";
import type { ModelDiscoveryInput } from "../generated/config";
import { idNum, type ApiId } from "../shared";
import { listModelConfigs, createModelConfig, updateModelConfig, selectModelConfig, deleteModelConfig, testModelConfig, previewModelTest, discoverConnectionModels } from "../modelConfigs";
import { normalizeOptionalProviderConfigId } from "../config/shared";

export const SYSTEM_IMAGE_CONFIG_ID = -1;
export { IMAGE_GENERATION_CONFIG_CHANGED_EVENT, subscribeImageGenerationConfigChanges } from "../modelConfigEvents";
export const normalizeImageConfigId = (id?: ApiId | null) => normalizeOptionalProviderConfigId(id, "图片配置 ID", SYSTEM_IMAGE_CONFIG_ID);
export const listImageConfigs = async () => (await listModelConfigs("image")).filter((model) => model.available);
export const listServerImageConfigs = () => listModelConfigs("image", "system");
export const loadImageConfigList = async () => ({ configs: await listImageConfigs() });
export async function addImageConfig(input: ImageConfigInput) {
  const config = await createModelConfig("image", input);
  return config;
}
export async function updateImageConfig(id: ApiId, input: UpdateImageConfigInput) {
  const config = await updateModelConfig("image", idNum(id), input.expected_revision, input.config);
  return config;
}
export async function setDefaultImageConfig(id: number) {
  await selectModelConfig("image", id);
}
export async function removeImageConfig(id: ApiId) {
  await deleteModelConfig("image", idNum(id));
}
export const testImageConfig = (configId: number) => testModelConfig("image", configId);
export const previewTestImageConfigRequest = (configId: number) => previewModelTest("image", configId);
export const detectImageConfigModels = (input: ModelDiscoveryInput) => discoverConnectionModels("image", input);
