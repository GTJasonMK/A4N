import type {
  EmbeddingConfigSummary,
} from "../generated/config";
import type {
  EmbeddingModelDownloadInfoSummary,
  EmbeddingModelIdentity as ApiEmbeddingModelIdentity,
  LocalEmbedTextsOutput as ApiLocalEmbedTextsOutput,
  LocalEmbeddingConfigInput as ApiLocalEmbeddingConfigInput,
  LocalEmbeddingModelSummary,
} from "../generated/host";

export type EmbeddingConfig = EmbeddingConfigSummary;
export type LocalEmbeddingConfigInput = ApiLocalEmbeddingConfigInput;

export type LocalEmbeddingModel = LocalEmbeddingModelSummary;
export type EmbeddingModelDownloadInfo = EmbeddingModelDownloadInfoSummary;
export type EmbeddingModelIdentity = ApiEmbeddingModelIdentity;
export type LocalEmbedTextsOutput = ApiLocalEmbedTextsOutput;
