import { apiInvoke } from "../index";
import { runtimeInvoke } from "../runtime";
import { idNum, type ApiId } from "../shared";
import type { CreateEmbeddingInput, UpdateEmbeddingInput, EmbeddingConfig, LocalEmbeddingModel, LocalEmbedTextsOutput, EmbeddingModelDownloadInfo, LocalEmbeddingConfigInput } from "./types";
import type { ConfigScope } from "../generated/config";
import type { ModelConfigScope } from "../modelDiscovery";
import { canUseLocalDesktopEmbedding } from "../../utils/runtimeMode";
import { readEmbeddingDevicePath } from "../modelSettingsMigration";
import { listModelConfigs, createModelConfig, updateModelConfig, deleteModelConfig, selectModelConfig, testModelConfig, previewModelTest } from "../modelConfigs";

export const listEmbeddingConfig = (scope: ConfigScope = "personal") => listModelConfigs("embedding", scope);
export const createEmbeddingConfig = (input: CreateEmbeddingInput) => createModelConfig("embedding", input);
export const updateEmbeddingConfig = (id: ApiId, input: UpdateEmbeddingInput) => updateModelConfig("embedding", idNum(id), input.expected_revision, input.config);
export const deleteEmbeddingConfig = (id: ApiId, scope: ConfigScope = "personal") => deleteModelConfig("embedding", idNum(id), scope);
export const setDefaultEmbeddingConfig = (id: ApiId, scope: ConfigScope = "personal") => selectModelConfig("embedding", idNum(id), scope);
export async function testEmbeddingConfig(id: ApiId, scope: ConfigScope = "personal"): Promise<void> {
  const configId = idNum(id);
  if (scope === "personal" && canUseLocalDesktopEmbedding()) {
    const config = (await listEmbeddingConfig(scope)).find((config) => config.id === configId);
    if (!config) throw new Error("Embedding 配置不存在");
    if (config.backend === "fastembed" || config.backend === "local_hash") {
      return runtimeInvoke("local_test_embedding_config", { input: localEmbeddingConfigInput(config) });
    }
  }
  return testModelConfig("embedding", configId, scope);
}
export const previewTestEmbeddingConfigRequest = (id: ApiId, scope: ConfigScope = "personal") => previewModelTest("embedding", idNum(id), scope);
export async function activeAccountEmbeddingConfig(): Promise<EmbeddingConfig> {
  const config = (await listEmbeddingConfig()).find((config) => config.is_default);
  if (!config) throw new Error("请先设置默认 Embedding 模型");
  if (!config.available) throw new Error("默认 Embedding 模型不可用，请检查厂家服务和连接");
  return config;
}
export async function localAccountEmbeddingConfig(): Promise<EmbeddingConfig | null> {
  if (!canUseLocalDesktopEmbedding()) return null;
  const config = await activeAccountEmbeddingConfig();
  return config.backend === "fastembed" || config.backend === "local_hash" ? config : null;
}
function usesScopedLocalDesktopEmbedding(scope: ModelConfigScope): boolean {
  return scope === "personal" && canUseLocalDesktopEmbedding();
}

export async function listLocalEmbeddingModels(
  scope: ModelConfigScope,
): Promise<LocalEmbeddingModel[]> {
  if (usesScopedLocalDesktopEmbedding(scope)) {
    return runtimeInvoke<LocalEmbeddingModel[]>("local_list_embedding_models");
  }
  return apiInvoke<LocalEmbeddingModel[]>("list_local_embedding_models");
}

export async function getEmbeddingModelDownloadInfo(
  model: string,
  scope: ModelConfigScope,
): Promise<EmbeddingModelDownloadInfo> {
  if (usesScopedLocalDesktopEmbedding(scope)) {
    return runtimeInvoke<EmbeddingModelDownloadInfo>(
      "local_get_embedding_model_download_info",
      {
        input: { model },
      },
    );
  }
  return apiInvoke<EmbeddingModelDownloadInfo>(
    "get_embedding_model_download_info",
    {
      input: { model },
    },
  );
}

export async function downloadEmbeddingModel(
  model: string,
  taskId: string,
  scope: ModelConfigScope,
): Promise<LocalEmbeddingModel> {
  if (usesScopedLocalDesktopEmbedding(scope)) {
    return runtimeInvoke<LocalEmbeddingModel>(
      "local_download_embedding_model",
      {
        input: { model, task_id: taskId },
      },
    );
  }
  return apiInvoke<LocalEmbeddingModel>("download_embedding_model", {
    input: { model, task_id: taskId },
  });
}

export async function cancelEmbeddingModelDownload(
  taskId: string,
  scope: ModelConfigScope,
): Promise<void> {
  if (usesScopedLocalDesktopEmbedding(scope)) {
    return runtimeInvoke<void>("local_cancel_embedding_model_download", {
      input: { task_id: taskId },
    });
  }
  return apiInvoke<void>("cancel_embedding_model_download", {
    input: { task_id: taskId },
  });
}

export async function deleteLocalEmbeddingModel(
  model: string,
  scope: ModelConfigScope,
): Promise<void> {
  if (usesScopedLocalDesktopEmbedding(scope)) {
    return runtimeInvoke<void>("local_delete_embedding_model", {
      input: { model },
    });
  }
  return apiInvoke<void>("delete_local_embedding_model", { input: { model } });
}

export async function embedTextsLocally(
  config: EmbeddingConfig,
  texts: string[],
): Promise<LocalEmbedTextsOutput> {
  if (!canUseLocalDesktopEmbedding()) {
    throw new Error("当前运行模式不支持本机桌面 Embedding");
  }
  return runtimeInvoke<LocalEmbedTextsOutput>("local_embed_texts", {
    input: { config: localEmbeddingConfigInput(config), texts },
  });
}

function localEmbeddingConfigInput(
  config: EmbeddingConfig,
): LocalEmbeddingConfigInput {
  return {
    backend: config.backend,
    model: config.model,
    dimension: config.dimension,
    batch_size: config.batch_size,
    local_model_path: readEmbeddingDevicePath(config.id),
  };
}
