import type { CreateVideoConfigInput, UpdateVideoConfigInput } from "./types";
import { videoConfigFromSummary } from "./types";
import type { ApiId } from "../shared";
import { idNum } from "../shared";
import { listModelConfigs, createModelConfig, updateModelConfig, selectModelConfig, deleteModelConfig, discoverConnectionModels } from "../modelConfigs";
import type { ModelDiscoveryInput } from "../generated/config";
import { normalizeOptionalProviderConfigId } from "../config/shared";

export const SYSTEM_VIDEO_CONFIG_ID = -1;
export const normalizeVideoConfigId = (id?: ApiId | null) => normalizeOptionalProviderConfigId(id, "视频配置 ID", SYSTEM_VIDEO_CONFIG_ID);
export const listVideoConfigs = async () => (await listModelConfigs("video")).filter((model) => model.available).map(videoConfigFromSummary);
export const listServerVideoConfigs = async () => (await listModelConfigs("video", "system")).map(videoConfigFromSummary);
export const loadVideoConfigList = async () => ({ configs: await listVideoConfigs() });
export const addVideoConfig = (input: CreateVideoConfigInput) => createModelConfig("video", input);
export const updateVideoConfig = (id: ApiId, input: UpdateVideoConfigInput) => updateModelConfig("video", idNum(id), input.expected_revision, input.config);
export const setDefaultVideoConfig = (id: number) => selectModelConfig("video", id);
export const removeVideoConfig = (id: ApiId) => deleteModelConfig("video", idNum(id));
export const detectVideoConfigModels = (input: ModelDiscoveryInput) => discoverConnectionModels("video", input);
