import type { ModelInputs, ModelSummaries } from "../../../api/modelConfigs";
import type { ModelAdapterDescriptor, ModelConfigBinding, ModelModality, PricingPlan, ProviderModelPreset, ProviderService } from "../../../api/generated/config";
import { clonePricingPlan } from "../config-list/pricing";

export type ModelSummary = ModelSummaries[ModelModality];
export interface ModelForm {
  name: string;
  model: string;
  serviceId: string;
  connectionId: string;
  numbers: Record<string, number>;
  sizes: string;
  durations: string;
  durationMode: "range" | "fixed";
  agentProtocol: string;
  options: string;
  pricing: PricingPlan;
}

export function videoDurationRange(adapter: Pick<ModelAdapterDescriptor, "min_duration_secs" | "limits"> | undefined, service: Pick<ProviderService, "limits"> | undefined) {
  return {
    min: adapter?.min_duration_secs ?? 1,
    max: Math.min(adapter?.limits.max_duration_secs ?? 60, service?.limits.max_duration_secs ?? 60),
  };
}

export function applyModelPreset(form: ModelForm, preset: ProviderModelPreset, kind: ModelModality): ModelForm {
  const next = { ...form, model: preset.model, name: form.name || preset.name };
  if (preset.parameters.modality === "llm" && kind === "llm") {
    next.numbers = { ...next.numbers, max_context_tokens: preset.parameters.max_context_tokens, max_output_tokens: preset.parameters.max_output_tokens };
    next.options = preset.parameters.extra_body_json ? JSON.stringify(preset.parameters.extra_body_json, null, 2) : "";
  } else if (preset.parameters.modality === "image" && kind === "image") {
    next.sizes = preset.parameters.supported_sizes.map((size) => size.width + "x" + size.height).join(", ");
  } else if (preset.parameters.modality === "embedding" && kind === "embedding") {
    next.numbers = { ...next.numbers, dimension: preset.parameters.dimension, batch_size: preset.parameters.batch_size };
  } else if (preset.parameters.modality === "video" && kind === "video") {
    const parameters = preset.parameters;
    next.numbers = { ...next.numbers, default_width: parameters.default_width, default_height: parameters.default_height, default_duration_secs: parameters.default_duration_secs, min_duration_secs: parameters.min_duration_secs, max_duration_secs: parameters.max_duration_secs, default_fps: parameters.default_fps };
    next.durationMode = parameters.supported_durations.length ? "fixed" : "range";
    next.durations = parameters.supported_durations.join(", ");
  }
  return next;
}

export function modelForm(model: ModelSummary | undefined, serviceId: string, connectionId: string): ModelForm {
  const numbers = { max_concurrent: 1, timeout_secs: 120, max_context_tokens: 32768, max_output_tokens: 4096, default_width: 1280, default_height: 720, default_duration_secs: 5, min_duration_secs: 1, max_duration_secs: 60, default_fps: 24, dimension: 384, batch_size: 16 };
  if (model) {
    for (const key of Object.keys(numbers) as (keyof typeof numbers)[]) {
      const value = (model as unknown as Record<string, unknown>)[key];
      if (typeof value === "number") numbers[key] = value;
    }
  }
  return {
    name: model?.name ?? "", model: model?.model ?? "", serviceId: model?.binding.service_id ?? serviceId,
    connectionId: model?.binding.connection_id?.toString() ?? connectionId, numbers,
    sizes: model && "supported_sizes" in model ? model.supported_sizes.map((size) => `${size.width}x${size.height}`).join(", ") : "1024x1024",
    durations: model && "supported_durations_json" in model && Array.isArray(model.supported_durations_json) ? model.supported_durations_json.join(", ") : "5, 10",
    durationMode: model && "duration_mode" in model ? model.duration_mode : "range",
    agentProtocol: model && "agent_protocol" in model ? model.agent_protocol : "native_tool_calling",
    options: model && "extra_body_json" in model && model.extra_body_json ? JSON.stringify(model.extra_body_json, null, 2) : "",
    pricing: clonePricingPlan(model?.pricing),
  };
}

export function parseImageSizes(value: string): { width: number; height: number }[] {
  return value.split(/[,，]/).map((part) => {
    const match = /^\s*(\d+)\s*[x×*]\s*(\d+)\s*$/.exec(part);
    if (!match) throw new Error("invalid_sizes");
    const width = Number(match[1]);
    const height = Number(match[2]);
    if (![width, height].every((value) => Number.isSafeInteger(value) && value > 0)) throw new Error("invalid_sizes");
    return { width, height };
  });
}

export function modelInput<K extends ModelModality>(kind: K, form: ModelForm, binding: ModelConfigBinding): ModelInputs[K] {
  const base = { name: form.name.trim(), model: form.model.trim(), binding, pricing: form.pricing };
  const n = form.numbers;
  let options: unknown = null;
  if (kind === "llm" && form.options.trim()) {
    options = JSON.parse(form.options);
    if (!options || typeof options !== "object" || Array.isArray(options)) throw new Error("invalid_options");
  }
  const inputs: ModelInputs = {
    llm: { ...base, max_concurrent: n.max_concurrent, timeout_secs: n.timeout_secs, max_context_tokens: n.max_context_tokens, max_output_tokens: n.max_output_tokens, agent_protocol: form.agentProtocol, extra_body_json: options },
    image: { ...base, max_concurrent: n.max_concurrent, supported_sizes: kind === "image" ? parseImageSizes(form.sizes) : [] },
    video: { ...base, max_concurrent: n.max_concurrent, default_width: n.default_width, default_height: n.default_height, default_duration_secs: n.default_duration_secs, min_duration_secs: n.min_duration_secs, max_duration_secs: n.max_duration_secs, default_fps: n.default_fps, duration_mode: form.durationMode, supported_durations_json: form.durationMode === "fixed" ? form.durations.split(/[,，]/).map((value) => Number(value.trim())) : null },
    embedding: { ...base, dimension: n.dimension, batch_size: n.batch_size },
  };
  return inputs[kind];
}
