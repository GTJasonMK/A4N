import type { CreateLlmInput, UpdateLlmInput } from "./types";
import { idNum, type ApiId } from "../shared";
import { listModelConfigs, createModelConfig, updateModelConfig, selectModelConfig, deleteModelConfig, testModelConfig, previewModelTest, discoverConnectionModels } from "../modelConfigs";
import type { ConfigScope, ModelDiscoveryInput } from "../generated/config";

export const SYSTEM_LLM_CONFIG_ID = -1;
export const listLlmConfig = async () => (await listModelConfigs("llm")).filter((model) => model.available);
export const listServerLlmConfig = () => listModelConfigs("llm", "system");
export const loadLlmConfigList = async () => ({ configs: await listLlmConfig() });
export const createLlmConfig = (input: CreateLlmInput) => createModelConfig("llm", input);
export const updateLlmConfig = (id: ApiId, input: UpdateLlmInput) => updateModelConfig("llm", idNum(id), input.expected_revision, input.config);
export const setDefaultLlmConfig = (configId: number, scope: ConfigScope = "personal") => selectModelConfig("llm", configId, scope);
export const deleteLlmConfig = (id: ApiId) => deleteModelConfig("llm", idNum(id));
export const testLlmConfig = (configId: number, scope: ConfigScope = "personal") => testModelConfig("llm", configId, scope);
export const previewTestLlmConfigRequest = (configId: number, scope: ConfigScope = "personal") => previewModelTest("llm", configId, scope);
export const detectLlmConfigModels = (input: ModelDiscoveryInput) => discoverConnectionModels("llm", input);
