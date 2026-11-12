import { videoConfigFromSummary } from "./types";
import type { ApiId } from "../shared";
import { listModelConfigs } from "../modelConfigs";
import { normalizeOptionalProviderConfigId } from "../config/shared";

export const SYSTEM_VIDEO_CONFIG_ID = -1;
export const normalizeVideoConfigId = (id?: ApiId | null) => normalizeOptionalProviderConfigId(id, "视频配置 ID", SYSTEM_VIDEO_CONFIG_ID);
export const listVideoConfigs = async () => (await listModelConfigs("video")).filter((model) => model.available).map(videoConfigFromSummary);
