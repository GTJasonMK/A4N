import { useId, useState } from "react";
import { BookInput } from "../../../components/ui/BookInput";
import { BookButton } from "../../../components/ui/BookButton";
import { ThemedSelect } from "../../../components/ui/ThemedSelect";
import { FormField } from "../config-list/FormField";
import { PricingPlanFields } from "../config-list/PricingPlanFields";
import { ConfigurationDialog } from "./ConfigurationDialog";
import { applyModelPreset, modelForm, modelInput, videoDurationRange, type ModelSummary } from "./modelForm";
import { createModelConfig, updateModelConfig, discoverConnectionModels, listModelConfigs } from "../../../api/modelConfigs";
import { rebaseDraft } from "./rebaseDraft";
import { confirmDialog } from "../../../components/feedback/ConfirmDialog";
import type { ConfigScope, ModelAdapterDescriptor, ModelModality, ModelProvider, ProviderConnectionSummary, ProviderModelPreset } from "../../../api/generated/config";
import { extractErrorMessage } from "../../../api";
import { useI18n, type MessageKey } from "../../../i18n";

const fields: Record<ModelModality, readonly (readonly [string, MessageKey])[]> = {
  llm: [["max_concurrent", "modelAccess.concurrency"], ["timeout_secs", "modelAccess.timeout"], ["max_context_tokens", "modelAccess.contextTokens"], ["max_output_tokens", "modelAccess.outputTokens"]],
  image: [["max_concurrent", "modelAccess.concurrency"]],
  video: [["max_concurrent", "modelAccess.concurrency"], ["default_width", "modelAccess.width"], ["default_height", "modelAccess.height"], ["default_duration_secs", "modelAccess.duration"], ["min_duration_secs", "modelAccess.minDuration"], ["max_duration_secs", "modelAccess.maxDuration"], ["default_fps", "modelAccess.fps"]],
  embedding: [["dimension", "modelAccess.dimension"], ["batch_size", "modelAccess.batchSize"]],
};

export function ModelEditor({ kind, model, preset, serviceId, provider, connections, adapters, connectionId, scope, onClose, onSaved }: {
  kind: ModelModality; model?: ModelSummary; preset?: ProviderModelPreset; serviceId?: string; provider: ModelProvider; connections: ProviderConnectionSummary[];
  adapters: ModelAdapterDescriptor[]; connectionId: string; scope: ConfigScope; onClose: () => void; onSaved: () => void;
}) {
  const { t } = useI18n();
  const services = provider.services.filter((service) => adapters.find((adapter) => adapter.id === service.adapter)?.modality === kind);
  const preferredService = services.find((service) => service.enabled && service.model_presets.length) ?? services.find((service) => service.enabled);
  const initial = modelForm(model, serviceId ?? preferredService?.id ?? "", connectionId);
  if (!model && preset) { initial.model = preset.model; initial.name = preset.name; }
  const initialService = services.find((service) => service.id === initial.serviceId);
  const initialPreset = initialService?.model_presets.find((preset) => preset.model === initial.model || preset.aliases.includes(initial.model)) ?? (!model ? initialService?.model_presets[0] : undefined);
  if (!model) {
    const selected = services.find((service) => service.id === initial.serviceId);
    const descriptor = adapters.find((adapter) => adapter.id === selected?.adapter);
    if (selected?.adapter === "local-hash") initial.model = "local-sha256-hash";
    if (kind === "video") {
      const { min, max } = videoDurationRange(descriptor, selected);
      initial.numbers = { ...initial.numbers, min_duration_secs: min, max_duration_secs: max, default_duration_secs: Math.min(Math.max(5, min), max) };
    }
  }
  if (!model && initialPreset) Object.assign(initial, applyModelPreset(initial, initialPreset, kind));
  const [form, setForm] = useState(initial);
  const [baseline, setBaseline] = useState(initial);
  const [revision, setRevision] = useState(model?.revision ?? 1);
  const [discovered, setDiscovered] = useState<string[]>([]);
  const [selectedPreset, setSelectedPreset] = useState(initialPreset?.model ?? "");
  const [discoveryError, setDiscoveryError] = useState<string | null>(null);
  const [discovering, setDiscovering] = useState(false);
  const listId = useId();
  const service = services.find((service) => service.id === form.serviceId);
  const adapter = adapters.find((adapter) => adapter.id === service?.adapter);
  const durationRange = videoDurationRange(adapter, service);
  const binding = { provider_id: provider.id, service_id: form.serviceId, connection_id: adapter?.requires_connection ? Number(form.connectionId) || null : null, scope };
  const chooseService = (serviceId: string) => {
    const next = services.find((service) => service.id === serviceId);
    const descriptor = adapters.find((adapter) => adapter.id === next?.adapter);
    const { min, max } = videoDurationRange(descriptor, next);
    const nextForm = { ...form, serviceId, model: next?.adapter === "local-hash" ? "local-sha256-hash" : form.model, options: "",
      numbers: kind === "video" ? { ...form.numbers, min_duration_secs: min, max_duration_secs: max, default_duration_secs: Math.min(Math.max(5, min), max) } : form.numbers,
    };
    const preset = next?.model_presets.find((preset) => preset.model === form.model || preset.aliases.includes(form.model)) ?? (!form.model ? next?.model_presets[0] : undefined);
    const updated = preset ? applyModelPreset(nextForm, preset, kind) : nextForm;
    setForm(form.model && next?.adapter !== "local-hash" ? { ...updated, model: form.model } : updated);
    setSelectedPreset(preset?.model ?? "");
    setDiscovered([]);
    setDiscoveryError(null);
  };
  return <ConfigurationDialog title={t(model ? "modelAccess.editModel" : "modelAccess.addModel")} dirty={JSON.stringify(form) !== JSON.stringify(baseline)} onClose={onClose} onReload={model ? async () => {
    const current = (await listModelConfigs(kind, scope)).find((item) => item.id === model.id);
    if (!current) throw new Error(t("modelAccess.modelDeleted"));
    const latest = modelForm(current, "", "");
    const rebased = rebaseDraft(baseline, form, latest);
    if (rebased.conflicting && !await confirmDialog({ title: t("common.unsavedChangesTitle"), message: t("modelAccess.overwriteConflict"), dialogType: "warning" })) return false;
    setBaseline(latest); setForm(rebased.draft); setRevision(current.revision);
    return true;
  } : undefined} onSave={async () => {
    if (!service?.enabled || !provider.enabled || !adapter) throw new Error(t("modelAccess.chooseService"));
    try {
      const input = modelInput(kind, form, binding);
      if (model) await updateModelConfig(kind, model.id, revision, input);
      else await createModelConfig(kind, input);
    } catch (error) {
      if (error instanceof Error && error.message === "invalid_sizes") throw new Error(t("modelAccess.invalidSizes"));
      if (error instanceof SyntaxError || error instanceof Error && error.message === "invalid_options") throw new Error(t("modelAccess.invalidJson"));
      throw error;
    }
    onSaved();
  }}>
    <div className="grid gap-4 sm:grid-cols-2">
      <FormField label={t("modelAccess.service")} required><ThemedSelect value={form.serviceId} onChange={chooseService}>
        <option value="" disabled>{t("modelAccess.selectService")}</option>
        {services.map((service) => <option key={service.id} value={service.id} disabled={!service.enabled}>{service.name}{service.enabled ? "" : ` (${t("modelAccess.disabled")})`}</option>)}
      </ThemedSelect></FormField>
      {adapter?.requires_connection && <FormField label={t("modelAccess.connection")} required><ThemedSelect value={form.connectionId} onChange={(connectionId) => setForm({ ...form, connectionId })}>
        <option value="" disabled>{t("modelAccess.selectConnection")}</option>
        {connections.map((connection) => <option key={connection.id} value={connection.id}>{connection.name}</option>)}
      </ThemedSelect></FormField>}
    </div>
    <FormField label={t("modelAccess.name")} required><BookInput required value={form.name} onChange={(event) => setForm({ ...form, name: event.target.value })} /></FormField>
    {service?.model_presets.length ? <FormField label={t("modelAccess.preset")}><ThemedSelect value={selectedPreset} onChange={(value) => {
      setSelectedPreset(value);
      const preset = service.model_presets.find((item) => item.model === value);
      const previous = service.model_presets.find((item) => item.model === form.model);
      if (preset) setForm(applyModelPreset(form.name === previous?.name ? { ...form, name: "" } : form, preset, kind));
    }}>{!selectedPreset && <option value="" disabled>{form.model || t("modelAccess.model")}</option>}{service.model_presets.map((preset) => <option key={preset.model} value={preset.model}>{preset.name} · {preset.model}</option>)}</ThemedSelect></FormField> : null}
    <div className="flex flex-wrap items-end gap-2">
      <div className="min-w-0 flex-1"><FormField label={t("modelAccess.model")} required><BookInput list={listId} required spellCheck={false} value={form.model} onChange={(event) => { setSelectedPreset(""); setForm({ ...form, model: event.target.value }); }} /></FormField></div>
      {kind !== "embedding" && !service?.model_presets.length && adapter?.supports_model_discovery && <BookButton variant="secondary" disabled={discovering || !binding.connection_id || !service?.enabled} onClick={async () => {
        setDiscovering(true); setDiscoveryError(null);
        try { const result = await discoverConnectionModels(kind, { binding }); setDiscovered(result.models.map((model) => model.id)); if (!result.models.length) setDiscoveryError(t("modelAccess.discoverEmpty")); }
        catch (error) { setDiscoveryError(extractErrorMessage(error, t("modelAccess.loadFailed"))); }
        finally { setDiscovering(false); }
      }}>{discovering ? t("common.loading") : t("modelAccess.discover")}</BookButton>}
    </div>
    <datalist id={listId}>{discovered.map((model) => <option key={model} value={model} />)}</datalist>
    {discoveryError && <p role="alert" className="break-words text-sm text-danger">{discoveryError}</p>}
    <div className="grid gap-4 sm:grid-cols-2">{fields[kind].map(([key, label]) => <FormField key={key} label={t(label)} required><BookInput type="number" min={kind === "video" && key.endsWith("duration_secs") ? durationRange.min : 1} max={kind === "video" && key.endsWith("duration_secs") ? durationRange.max : undefined} step={1} required value={form.numbers[key]} onChange={(event) => setForm({ ...form, numbers: { ...form.numbers, [key]: event.target.valueAsNumber } })} /></FormField>)}</div>
    {kind === "image" && <FormField label={t("modelAccess.sizes")} required><BookInput required value={form.sizes} placeholder={t("modelAccess.sizesPlaceholder")} onChange={(event) => setForm({ ...form, sizes: event.target.value })} /></FormField>}
    {kind === "video" && <div className="grid gap-4 sm:grid-cols-2"><FormField label={t("modelAccess.durationMode")}><ThemedSelect value={form.durationMode} onChange={(durationMode) => setForm({ ...form, durationMode: durationMode === "fixed" ? "fixed" : "range" })}><option value="range">{t("modelAccess.range")}</option><option value="fixed">{t("modelAccess.fixed")}</option></ThemedSelect></FormField>
      {form.durationMode === "fixed" && <FormField label={t("modelAccess.fixedDurations")} required><BookInput required value={form.durations} onChange={(event) => setForm({ ...form, durations: event.target.value })} /></FormField>}
    </div>}
    {kind === "llm" && <details className="border-t border-book-border/40 pt-3"><summary className="cursor-pointer text-sm font-semibold">{t("modelAccess.advanced")}</summary><div className="mt-3 space-y-4">
      <FormField label={t("modelAccess.agentProtocol")}><ThemedSelect value={form.agentProtocol} onChange={(agentProtocol) => setForm({ ...form, agentProtocol })}><option value="native_tool_calling">{t("modelAccess.nativeTools")}</option><option value="json_compat">{t("modelAccess.jsonTools")}</option></ThemedSelect></FormField>
      <FormField label={t("modelAccess.requestOptions")}><textarea className="a4n-book-input min-h-32 w-full rounded-md border border-book-border bg-book-bg p-3 font-mono text-xs" value={form.options} spellCheck={false} onChange={(event) => setForm({ ...form, options: event.target.value })} /></FormField>
    </div></details>}
    <PricingPlanFields kind={kind} value={form.pricing} onChange={(pricing) => setForm({ ...form, pricing })} />
  </ConfigurationDialog>;
}
