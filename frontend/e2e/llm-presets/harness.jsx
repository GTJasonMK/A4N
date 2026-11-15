import React from "react";
import { createRoot } from "react-dom/client";
import { ProviderSettingsPanel } from "../../src/pages/settings/providers/ProviderSettingsPanel";
import { I18nProvider } from "../../src/i18n";
import { useAuthStore } from "../../src/store/auth";
import { initializePortableStorage } from "../../src/utils/portableStorage";
import { ToastContainer } from "../../src/components/feedback/Toast";
import { ConfirmDialogHost } from "../../src/components/feedback/ConfirmDialog";
import { installTauriEventMock } from "../tauriEventMock.js";
import "../../src/index.css";

const parameters = new URLSearchParams(location.search);
const scope = parameters.get("scope") ?? "personal";
const limits = { max_reference_images: null, max_duration_secs: null, tools: null, vision: null, last_frame: null };
const textOptions = { reasoning_replay: false, prompt_cache_options: false, native_json_schema: true };
const adapters = [
  ["llm-chat-completions", "Chat Completions", "llm"], ["llm-responses", "Responses", "llm"],
  ["openai-compatible-image", "Images", "image"], ["openai-compatible-video", "Video Jobs", "video"], ["embedding-api", "Embeddings", "embedding"],
  ["seedance2-video", "Seedance JSON", "video"],
].map(([id, display_name, modality]) => ({ id, display_name, modality, requires_connection: true, requires_api_key: true, supports_model_discovery: true, limits: modality === "video" ? { ...limits, max_duration_secs: 60 } : limits, min_duration_secs: modality === "video" ? 1 : null }));
const services = adapters.map((adapter, index) => ({ id: `service-${index}`, name: adapter.display_name, adapter: adapter.id, enabled: true, api_key_required: true, default_base_url: "https://example.invalid/v1", trusted_internal_origin: false, limits, model_presets: index === 0 ? [
  { model: "writing-model", name: "写作模型预设", aliases: ["proxy-writing"], parameters: { modality: "llm", max_context_tokens: 32768, max_output_tokens: 4096, extra_body_json: null } },
  { model: "second-model", name: "另一个预设", aliases: [], parameters: { modality: "llm", max_context_tokens: 131072, max_output_tokens: 16384, extra_body_json: { seed: 7 } } },
  { model: "third-model", name: "工作模型", aliases: [], parameters: { modality: "llm", max_context_tokens: 32768, max_output_tokens: 4096 } },
  { model: "fourth-model", name: "备用模型", aliases: [], parameters: { modality: "llm", max_context_tokens: 32768, max_output_tokens: 4096 } },
] : [], text_options: adapter.modality === "llm" ? textOptions : { ...textOptions, native_json_schema: false } }));
const state = {
  catalog: { providers: [{ id: "example", name: "示例厂家", enabled: true, revision: 1, services }, { id: "second", name: "另一个厂家", enabled: true, revision: 1, services: [services[0]] }], adapters },
  connections: [{ id: 1, provider_id: "example", name: "写作连接", scope, base_url: "https://example.invalid/v1", has_api_key: true, revision: 1 }],
  models: { llm: [], image: [], video: [], embedding: [] }, calls: [], failSave: false, failLoad: false,
};
function summary(config, kind, id) {
  const provider = state.catalog.providers.find((item) => item.id === config.binding.provider_id);
  const service = provider.services.find((item) => item.id === config.binding.service_id);
  const connection = state.connections.find((item) => item.id === config.binding.connection_id);
  return { ...config, id, revision: 1, is_default: state.models[kind].length === 0, available: Boolean(provider.enabled && service.enabled && connection?.has_api_key), effective_limits: limits, provider: "custom-chat-completions", backend: service.adapter, base_url: connection?.base_url ?? "", has_api_key: connection?.has_api_key ?? false };
}
const first = summary({ name: "写作模型", binding: { provider_id: "example", service_id: "service-0", connection_id: 1, scope }, model: "writing-model", max_concurrent: 2, timeout_secs: 120, max_context_tokens: 262144, max_output_tokens: 8192, agent_protocol: "native_tool_calling", extra_body_json: { seed: 4 }, pricing: {} }, "llm", 1);
state.models.llm.push(first);
if (scope === "personal") state.models.llm.push({ ...first, id: -1, name: "系统默认模板", binding: { ...first.binding, connection_id: null }, is_default: false, available: false, has_api_key: false });
if (parameters.has("overflow")) {
  state.catalog.providers.push(...Array.from({ length: 24 }, (_, index) => ({ id: `scroll-provider-${index}`, name: `滚动测试厂家 ${index + 1}`, enabled: true, revision: 1, services })));
  state.models.llm.push(...Array.from({ length: 24 }, (_, index) => summary({ ...first, name: `滚动测试模型 ${index + 1}` }, "llm", 100 + index)));
}
window.__PROVIDER_ACCESS_E2E__ = state;
window.__TAURI_INTERNALS__ = { invoke: async (command, args) => {
  if (command === "invoke_host_command") { command = args.command; args = args.args; }
  if (command === "get_all_frontend_state") return { "a4n:current_user_id": "1" };
  if (["log_from_frontend", "set_frontend_state", "delete_frontend_state"].includes(command)) return;
  state.calls.push({ command, args });
  if (state.failLoad && command.startsWith("list_")) throw new Error("测试：连接暂不可用");
  if (state.failSave && /^(create_|update_|add_|admin_)/.test(command)) throw new Error("测试：版本已变化，请重新读取");
  if (command === "list_model_provider_catalog") return structuredClone(state.catalog);
  if (command === "list_provider_connections") return structuredClone(state.connections);
  const listKind = { list_llm_config: "llm", list_image_configs: "image", list_video_configs: "video", list_embedding_config: "embedding" }[command];
  if (listKind) return structuredClone(state.models[listKind]);
  if (command === "create_provider_connection") {
    const saved = { ...args.input, id: state.connections.length + 1, has_api_key: Boolean(args.input.api_key), revision: 1 };
    delete saved.api_key; state.connections.push(saved); return saved;
  }
  if (command === "update_provider_connection") {
    const current = state.connections.find((item) => item.id === args.input.connection_id);
    if (current.revision !== args.input.expected_revision) throw new Error("测试：版本已变化，请重新读取");
    Object.assign(current, { name: args.input.name, base_url: args.input.base_url, revision: current.revision + 1, has_api_key: args.input.credential.action === "keep" ? current.has_api_key : args.input.credential.action === "replace" });
    return current;
  }
  const createKind = { create_llm_config: "llm", add_image_config: "image", add_video_config: "video", create_embedding_config: "embedding" }[command];
  if (createKind) { const saved = summary(args.input, createKind, 10 + state.models[createKind].length); state.models[createKind].push(saved); return saved; }
  const updateKind = { update_llm_config: "llm", update_image_config: "image", update_video_config: "video", update_embedding_config: "embedding" }[command];
  if (updateKind) {
    const current = state.models[updateKind].find((item) => item.id === args.configId);
    if (current.revision !== args.input.expected_revision) throw new Error("测试：版本已变化，请重新读取");
    Object.assign(current, args.input.config, { revision: current.revision + 1 });
    return structuredClone(current);
  }
  if (command === "admin_create_model_provider") { state.catalog.providers.push(args.input); return args.input; }
  if (command === "admin_update_model_provider") { state.catalog.providers = state.catalog.providers.map((item) => item.id === args.input.id ? { ...args.input, revision: item.revision + 1 } : item); return args.input; }
  if (command.startsWith("detect_")) return { models: [{ id: "discovered-model", name: "Discovered model", owned_by: null }] };
  if (command === "select_system_model") { state.models[args.input.modality].forEach((item) => { item.is_default = item.id === -1; if (item.id === -1) { item.binding.connection_id = args.input.connection_id; item.available = true; } }); return; }
  const defaultKind = { set_default_llm_config: "llm", set_default_image_config: "image", set_default_video_config: "video", set_default_embedding_config: "embedding" }[command];
  if (defaultKind) { state.models[defaultKind].forEach((model) => { model.is_default = model.id === args.configId; }); return; }
  throw new Error(`Unexpected test command: ${command}`);
} };
installTauriEventMock(window.__TAURI_INTERNALS__);
await initializePortableStorage();
useAuthStore.setState({ initialized: true, user: { id: 1, role: scope === "system" ? "admin" : "user" }, modelMigrationError: null });
createRoot(document.getElementById("root")).render(<I18nProvider initialLocale={parameters.get("locale") ?? "zh-CN"}><main className="flex h-dvh min-h-0 flex-col"><section className="a4n-settings-content content-wide min-w-0 flex min-h-0 flex-1 flex-col overflow-y-auto overflow-x-hidden a4n-page-container md:overflow-hidden"><div className="min-h-0 flex-1 overflow-visible md:flex md:flex-col md:overflow-hidden"><ProviderSettingsPanel scope={scope} /></div></section></main><ToastContainer /><ConfirmDialogHost /></I18nProvider>);
