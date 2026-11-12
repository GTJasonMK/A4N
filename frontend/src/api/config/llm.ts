import { listModelConfigs } from "../modelConfigs";

export const listLlmConfig = async () => (await listModelConfigs("llm")).filter((model) => model.available);
