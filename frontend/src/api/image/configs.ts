import type { ApiId } from "../shared";
import { listModelConfigs } from "../modelConfigs";
import { normalizeOptionalProviderConfigId } from "../config/shared";

export const SYSTEM_IMAGE_CONFIG_ID = -1;
export { IMAGE_GENERATION_CONFIG_CHANGED_EVENT, subscribeImageGenerationConfigChanges } from "../modelConfigEvents";
export const normalizeImageConfigId = (id?: ApiId | null) => normalizeOptionalProviderConfigId(id, "图片配置 ID", SYSTEM_IMAGE_CONFIG_ID);
export const listImageConfigs = async () => (await listModelConfigs("image")).filter((model) => model.available);
