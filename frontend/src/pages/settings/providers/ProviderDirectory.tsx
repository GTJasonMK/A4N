import { useState } from "react";
import { Modal } from "../../../components/ui/Modal";
import { BookButton } from "../../../components/ui/BookButton";
import { BookInput } from "../../../components/ui/BookInput";
import { ThemedSelect } from "../../../components/ui/ThemedSelect";
import { FormField } from "../config-list/FormField";
import { ConfigurationDialog } from "./ConfigurationDialog";
import { createModelProvider, updateModelProvider, deleteModelProvider, listModelProviderCatalog } from "../../../api/providerAccess";
import { rebaseDraft } from "./rebaseDraft";
import type { ModelAdapterDescriptor, ModelProvider, ModelProviderCatalog, ProviderModelPreset, ProviderService, ServiceLimits } from "../../../api/generated/config";
import { confirmDialog } from "../../../components/feedback/ConfirmDialog";
import { extractErrorMessage } from "../../../api";
import { useI18n, type MessageKey } from "../../../i18n";

function newService(adapter: ModelAdapterDescriptor, id: string): ProviderService {
  return { id, name: adapter.display_name, adapter: adapter.id, enabled: true, api_key_required: adapter.requires_api_key, default_base_url: null, trusted_internal_origin: false,
    model_presets: [],
    limits: { max_reference_images: null, max_duration_secs: null, tools: null, vision: null, last_frame: null },
    text_options: { reasoning_replay: false, prompt_cache_options: false, native_json_schema: false },
  };
}

function newPreset(adapter: ModelAdapterDescriptor, index: number): ProviderModelPreset {
  if (adapter.modality === "llm") return { model: "", name: "Model " + index, aliases: [], parameters: { modality: "llm", max_context_tokens: 32768, max_output_tokens: 4096 } };
  if (adapter.modality === "image") return { model: "", name: "Image " + index, aliases: [], parameters: { modality: "image", supported_sizes: [{ width: 1024, height: 1024 }] } };
  if (adapter.modality === "embedding") return { model: "", name: "Embedding " + index, aliases: [], parameters: { modality: "embedding", dimension: 1024, batch_size: 16 } };
  return { model: "", name: "Video " + index, aliases: [], parameters: { modality: "video", default_width: 1280, default_height: 720, default_duration_secs: 5, min_duration_secs: adapter.min_duration_secs ?? 1, max_duration_secs: adapter.limits.max_duration_secs ?? 60, default_fps: 24, supported_durations: [] } };
}

export function ProviderDirectory({ catalog, onClose, onChanged }: { catalog: ModelProviderCatalog; onClose: () => void; onChanged: () => void }) {
  const { t } = useI18n();
  const [editing, setEditing] = useState<ModelProvider | "new" | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  return <Modal isOpen title={t("modelAccess.manageProviders")} onClose={() => { if (!busy) onClose(); }} maxWidthClassName="max-w-3xl" headerExtra={<BookButton disabled={busy || !catalog.adapters.length} onClick={() => setEditing("new")}>{t("modelAccess.addProvider")}</BookButton>}>
    {error && <p role="alert" className="mb-3 break-words text-sm text-danger">{error}</p>}
    <div className="divide-y divide-book-border/40">{catalog.providers.map((provider) => <div key={provider.id} className="flex flex-wrap items-start justify-between gap-3 py-3">
      <div className="min-w-0 flex-1"><p className="break-words text-sm font-semibold">{provider.name}{!provider.enabled && <span className="ml-2 text-xs font-normal text-book-text-muted">{t("modelAccess.disabled")}</span>}</p><p className="mt-1 break-words text-xs text-book-text-muted">{provider.services.map((service) => service.name).join(", ")}</p></div>
      <div className="flex gap-1"><BookButton size="sm" variant="ghost" disabled={busy} onClick={() => setEditing(provider)}>{t("common.edit")}</BookButton><BookButton size="sm" variant="ghost" disabled={busy} onClick={async () => {
        if (!await confirmDialog({ title: t("common.delete"), message: t("modelAccess.removeMessage", { name: provider.name }), dialogType: "warning" })) return;
        setBusy(true); setError(null);
        try { await deleteModelProvider({ id: provider.id, expected_revision: provider.revision }); onChanged(); }
        catch (error) { setError(extractErrorMessage(error, t("modelAccess.saveFailed"))); }
        finally { setBusy(false); }
      }}>{t("common.delete")}</BookButton></div>
    </div>)}</div>
    {editing && <ProviderEditor key={editing === "new" ? "new" : editing.id} provider={editing === "new" ? undefined : editing} adapters={catalog.adapters} onClose={() => setEditing(null)} onSaved={() => { setEditing(null); onChanged(); }} />}
  </Modal>;
}

function ProviderEditor({ provider, adapters, onClose, onSaved }: { provider?: ModelProvider; adapters: ModelAdapterDescriptor[]; onClose: () => void; onSaved: () => void }) {
  const { t } = useI18n();
  const initial: ModelProvider = provider ?? { id: "", name: "", enabled: true, revision: 1, services: [newService(adapters[0], "service-1")] };
  const [form, setForm] = useState(initial);
  const [baseline, setBaseline] = useState(initial);
  const update = (index: number, service: ProviderService) => setForm({ ...form, services: form.services.map((current, i) => i === index ? service : current) });
  return <ConfigurationDialog title={t(provider ? "modelAccess.editProvider" : "modelAccess.addProvider")} dirty={JSON.stringify(form) !== JSON.stringify(baseline)} onClose={onClose} onReload={provider ? async () => {
    const current = (await listModelProviderCatalog()).providers.find((item) => item.id === provider.id);
    if (!current) throw new Error(t("modelAccess.providerDeleted"));
    const rebased = rebaseDraft(baseline, form, current);
    if (rebased.conflicting && !await confirmDialog({ title: t("common.unsavedChangesTitle"), message: t("modelAccess.overwriteConflict"), dialogType: "warning" })) return false;
    setBaseline(current); setForm({ ...rebased.draft, revision: current.revision });
    return true;
  } : undefined} onSave={async () => {
    if (provider) await updateModelProvider(form); else await createModelProvider(form);
    onSaved();
  }}>
    <div className="grid gap-4 sm:grid-cols-2"><FormField label={t("modelAccess.providerId")} required><BookInput required pattern="[a-z0-9_-]+" maxLength={80} disabled={Boolean(provider)} value={form.id} onChange={(event) => setForm({ ...form, id: event.target.value })} /></FormField><FormField label={t("modelAccess.name")} required><BookInput required maxLength={256} value={form.name} onChange={(event) => setForm({ ...form, name: event.target.value })} /></FormField></div>
    <Toggle label={t("modelAccess.enabled")} value={form.enabled} onChange={(enabled) => setForm({ ...form, enabled })} />
    <div className="space-y-5">{form.services.map((service, index) => {
      const adapter = adapters.find((adapter) => adapter.id === service.adapter);
      return <section key={index} className="space-y-4 border-t border-book-border/40 pt-4">
        <div className="grid gap-4 sm:grid-cols-2"><FormField label={t("modelAccess.serviceId")} required><BookInput required pattern="[a-z0-9_-]+" maxLength={80} value={service.id} onChange={(event) => update(index, { ...service, id: event.target.value })} /></FormField><FormField label={t("modelAccess.name")} required><BookInput required maxLength={256} value={service.name} onChange={(event) => update(index, { ...service, name: event.target.value })} /></FormField></div>
        <FormField label={t("modelAccess.adapter")}><ThemedSelect value={service.adapter} onChange={(id) => {
          const next = adapters.find((adapter) => adapter.id === id);
          if (next) update(index, { ...newService(next, service.id), name: service.name, enabled: service.enabled });
        }}>{adapters.map((adapter) => <option key={adapter.id} value={adapter.id}>{t(`modelAccess.${adapter.modality}`)} / {adapter.display_name}</option>)}</ThemedSelect></FormField>
        {adapter && <details className="border-t border-book-border/40 pt-3">
          <summary className="cursor-pointer text-sm font-semibold">{t("modelAccess.presets")}</summary>
          <div className="mt-3 space-y-3">{service.model_presets.map((preset, presetIndex) => <div key={presetIndex} className="grid gap-2 sm:grid-cols-[minmax(0,1fr)_minmax(0,1fr)_auto]">
            <BookInput required placeholder={t("modelAccess.model")} value={preset.model} onChange={(event) => update(index, { ...service, model_presets: service.model_presets.map((item, itemIndex) => itemIndex === presetIndex ? { ...item, model: event.target.value } : item) })} />
            <BookInput required placeholder={t("modelAccess.name")} value={preset.name} onChange={(event) => update(index, { ...service, model_presets: service.model_presets.map((item, itemIndex) => itemIndex === presetIndex ? { ...item, name: event.target.value } : item) })} />
            <BookButton size="sm" variant="ghost" onClick={() => update(index, { ...service, model_presets: service.model_presets.filter((_, itemIndex) => itemIndex !== presetIndex) })}>{t("common.delete")}</BookButton>
          </div>)}</div>
          <BookButton size="sm" variant="secondary" onClick={() => update(index, { ...service, model_presets: [...service.model_presets, newPreset(adapter!, service.model_presets.length + 1)] })}>{t("modelAccess.addPreset")}</BookButton>
        </details>}
        <div className="flex flex-wrap gap-5"><Toggle label={t("modelAccess.enabled")} value={service.enabled} onChange={(enabled) => update(index, { ...service, enabled })} />{adapter?.requires_connection && <Toggle label={t("modelAccess.authRequired")} disabled={adapter.requires_api_key} value={service.api_key_required} onChange={(api_key_required) => update(index, { ...service, api_key_required })} />}</div>
        {adapter?.requires_connection && <><FormField label={t("modelAccess.defaultAddress")}><BookInput type="url" value={service.default_base_url ?? ""} onChange={(event) => update(index, { ...service, default_base_url: event.target.value || null })} /></FormField><Toggle label={t("modelAccess.trustedInternal")} value={service.trusted_internal_origin} onChange={(trusted_internal_origin) => update(index, { ...service, trusted_internal_origin })} /></>}
        {adapter?.modality !== "embedding" && <div className="grid gap-4 sm:grid-cols-2">{([
          ["max_reference_images", "modelAccess.maxReferences", adapter?.modality === "image" || adapter?.modality === "video"],
          ["max_duration_secs", "modelAccess.serviceMaxDuration", adapter?.modality === "video"],
        ] as const).filter(([, , visible]) => visible).map(([key, label]) => <FormField key={key} label={t(label)}><BookInput type="number" min={key === "max_duration_secs" ? 1 : 0} step={1} value={service.limits[key] ?? ""} onChange={(event) => update(index, { ...service, limits: { ...service.limits, [key]: event.target.value === "" ? null : event.target.valueAsNumber } })} /></FormField>)}</div>}
        <div className="grid gap-4 sm:grid-cols-2">{([
          ["tools", "modelAccess.tools", adapter?.modality === "llm"], ["vision", "modelAccess.vision", adapter?.modality === "llm"], ["last_frame", "modelAccess.lastFrame", adapter?.modality === "video"],
        ] as readonly (readonly [keyof ServiceLimits, MessageKey, boolean])[]).filter(([, , visible]) => visible).map(([key, label]) => <FormField key={key} label={t(label)}><ThemedSelect value={service.limits[key] == null ? "inherit" : service.limits[key] ? "yes" : "no"} onChange={(value) => update(index, { ...service, limits: { ...service.limits, [key]: value === "inherit" ? null : value === "yes" } })}><option value="inherit">{t("modelAccess.inheritCapability")}</option><option value="yes">{t("common.yes")}</option><option value="no">{t("common.no")}</option></ThemedSelect></FormField>)}</div>
        {adapter?.modality === "llm" && <div className="flex flex-wrap gap-5">
          {service.adapter === "llm-chat-completions" && <Toggle label={t("modelAccess.reasoningReplay")} value={service.text_options.reasoning_replay} onChange={(reasoning_replay) => update(index, { ...service, text_options: { ...service.text_options, reasoning_replay } })} />}
          {["llm-chat-completions", "llm-responses"].includes(service.adapter) && <Toggle label={t("modelAccess.cacheOptions")} value={service.text_options.prompt_cache_options} onChange={(prompt_cache_options) => update(index, { ...service, text_options: { ...service.text_options, prompt_cache_options } })} />}
          <Toggle label={t("modelAccess.nativeSchema")} value={service.text_options.native_json_schema} onChange={(native_json_schema) => update(index, { ...service, text_options: { ...service.text_options, native_json_schema } })} />
        </div>}
        <BookButton size="sm" variant="ghost" disabled={form.services.length === 1} onClick={() => setForm({ ...form, services: form.services.filter((_, i) => i !== index) })}>{t("modelAccess.removeService")}</BookButton>
      </section>;
    })}</div>
    <BookButton variant="secondary" onClick={() => {
      let id = form.services.length + 1;
      while (form.services.some((service) => service.id === `service-${id}`)) id += 1;
      setForm({ ...form, services: [...form.services, newService(adapters[0], `service-${id}`)] });
    }}>{t("modelAccess.addService")}</BookButton>
  </ConfigurationDialog>;
}

function Toggle({ label, value, disabled, onChange }: { label: string; value: boolean; disabled?: boolean; onChange: (value: boolean) => void }) {
  return <label className="inline-flex min-h-8 items-center gap-2 text-sm text-book-text-sub"><input type="checkbox" checked={value} disabled={disabled} onChange={(event) => onChange(event.target.checked)} />{label}</label>;
}
