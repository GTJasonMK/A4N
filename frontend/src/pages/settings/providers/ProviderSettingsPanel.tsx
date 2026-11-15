import { useCallback, useEffect, useRef, useState } from "react";
import { BookButton } from "../../../components/ui/BookButton";
import { ThemedSelect } from "../../../components/ui/ThemedSelect";
import { LoadingSpinner } from "../../../components/ui/LoadingSpinner";
import { RequestPreviewModal } from "../../../components/feedback/RequestPreviewModal";
import { confirmDialog } from "../../../components/feedback/ConfirmDialog";
import { useToast } from "../../../components/feedback/Toast";
import { FormField } from "../config-list/FormField";
import { ConnectionEditor } from "./ConnectionEditor";
import { ModelEditor } from "./ModelEditor";
import { ConfigurationDialog } from "./ConfigurationDialog";
import { ProviderDirectory } from "./ProviderDirectory";
import { EmbeddingTools } from "./EmbeddingTools";
import { testEmbeddingConfig } from "../../../api/config/embedding";
import { type ModelSummary } from "./modelForm";
import { listModelProviderCatalog, listProviderConnections, deleteProviderConnection, selectSystemModel } from "../../../api/providerAccess";
import { listModelConfigs, deleteModelConfig, selectModelConfig, testModelConfig, previewModelTest } from "../../../api/modelConfigs";
import type { ConfigScope, ModelModality, ModelProviderCatalog, ProviderConnectionSummary, ProviderModelPreset } from "../../../api/generated/config";
import type { ModelRequestPreview } from "../../../api/requestPreview";
import { extractErrorMessage } from "../../../api";
import { useAuthStore } from "../../../store/auth";
import { useI18n } from "../../../i18n";
import { useDirty } from "../../../components/navigation/dirtyRegistry";

const kinds = ["llm", "image", "video", "embedding"] as const;
interface Data {
  catalog: ModelProviderCatalog;
  connections: ProviderConnectionSummary[];
  models: Record<ModelModality, ModelSummary[]>;
}
type Dialog = { type: "connection"; connection?: ProviderConnectionSummary } | { type: "model"; model?: ModelSummary; preset?: ProviderModelPreset; serviceId?: string } | { type: "template" } | { type: "directory" };

export function ProviderSettingsPanel({ scope = "personal" }: { scope?: ConfigScope }) {
  const userId = useAuthStore((state) => state.user?.id);
  return <ProviderSettingsContent key={`${userId}:${scope}`} scope={scope} />;
}

function ProviderSettingsContent({ scope }: { scope: ConfigScope }) {
  const { t } = useI18n();
  const migrationError = useAuthStore((state) => state.modelMigrationError);
  const retryMigration = useAuthStore((state) => state.retryModelMigration);
  const [data, setData] = useState<Data | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [providerId, setProviderId] = useState("");
  const [connectionId, setConnectionId] = useState("");
  const [kind, setKind] = useState<ModelModality>("llm");
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const [busy, setBusy] = useState(false);
  useDirty(`provider-operation:${scope}`, busy, undefined, () => !busy);
  const [preview, setPreview] = useState<{ kind: Exclude<ModelModality, "video">; id: number; data: ModelRequestPreview | null } | null>(null);
  const [previewLoading, setPreviewLoading] = useState(false);
  const requestSequence = useRef(0);
  const refresh = useCallback(async () => {
    const sequence = ++requestSequence.current;
    setLoading(true); setError(null);
    try {
      const [catalog, connections, llm, image, video, embedding] = await Promise.all([
        listModelProviderCatalog(), listProviderConnections(scope),
        listModelConfigs("llm", scope), listModelConfigs("image", scope), listModelConfigs("video", scope), listModelConfigs("embedding", scope),
      ]);
      if (sequence === requestSequence.current) setData({ catalog, connections, models: { llm, image, video, embedding } });
    } catch (reason) { if (sequence === requestSequence.current) setError(extractErrorMessage(reason, t("modelAccess.loadFailed"))); }
    finally { if (sequence === requestSequence.current) setLoading(false); }
  }, [scope, t]);
  useEffect(() => { void refresh(); return () => { requestSequence.current += 1; }; }, [refresh]);
  const provider = data?.catalog.providers.find((provider) => provider.id === providerId)
    ?? data?.catalog.providers.find((provider) => provider.id === data.models.llm.find((model) => model.is_default)?.binding.provider_id)
    ?? data?.catalog.providers.find((provider) => provider.id === data.connections[0]?.provider_id)
    ?? data?.catalog.providers.find((provider) => provider.enabled)
    ?? data?.catalog.providers[0];
  const connections = data?.connections.filter((connection) => connection.provider_id === provider?.id) ?? [];
  const currentConnection = connections.find((connection) => String(connection.id) === connectionId)
    ?? (connectionId === "local" ? undefined : connections[0]);
  const local = provider?.services.some((service) => data?.catalog.adapters.find((adapter) => adapter.id === service.adapter)?.requires_connection === false) ?? false;
  const activeConnectionId = currentConnection ? String(currentConnection.id) : "local";
  const supportedKinds = kinds.filter((kind) => provider?.services.some((service) => data?.catalog.adapters.some((adapter) => adapter.id === service.adapter && adapter.modality === kind)));
  const activeKind = supportedKinds.includes(kind) ? kind : supportedKinds[0] ?? "llm";
  const models = data?.models[activeKind].filter((model) => model.binding.provider_id === provider?.id
    && (model.binding.connection_id === (currentConnection?.id ?? null) || model.id === -1 && model.binding.connection_id === null)) ?? [];
  const canAddModel = provider?.enabled && provider.services.some((service) => service.enabled && data?.catalog.adapters.some((adapter) => adapter.id === service.adapter && adapter.modality === activeKind && (Boolean(currentConnection) || !adapter.requires_connection)));
  const availableModels: { preset: ProviderModelPreset; serviceId: string }[] = [];
  const listedModels = new Set(models.map((model) => model.model));
  for (const service of provider?.services ?? []) {
    if (!service.enabled || !data?.catalog.adapters.some((adapter) => adapter.id === service.adapter && adapter.modality === activeKind)) continue;
    for (const preset of service.model_presets) {
      if ([preset.model, ...preset.aliases].some((model) => listedModels.has(model))) continue;
      listedModels.add(preset.model);
      availableModels.push({ preset, serviceId: service.id });
    }
  }
  const hasPresets = provider?.services.some((service) => service.enabled && service.model_presets.some((preset) => preset.parameters.modality === activeKind));
  const saved = () => { setDialog(null); void refresh(); };
  const perform = async (operation: () => Promise<unknown>) => {
    setBusy(true); setError(null);
    try { await operation(); await refresh(); }
    catch (reason) { setError(extractErrorMessage(reason, t("modelAccess.saveFailed"))); }
    finally { setBusy(false); }
  };
  return <div className="custom-scrollbar flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto md:h-full lg:overflow-hidden">
    <div className="flex shrink-0 flex-wrap items-center justify-between gap-3">
      <h2 className="text-base font-semibold text-book-text-main">{t("modelAccess.title")}</h2>
      <div className="flex flex-wrap gap-2">
        {scope === "system" && <BookButton variant="secondary" disabled={!data || busy} onClick={() => setDialog({ type: "directory" })}>{t("modelAccess.manageProviders")}</BookButton>}
        <BookButton variant="ghost" disabled={loading || busy} onClick={() => { void refresh(); }}>{t("modelAccess.refresh")}</BookButton>
      </div>
    </div>
    {migrationError && scope === "personal" && <div role="alert" className="space-y-2 border-l-2 border-warning pl-3 text-sm"><p>{t("modelAccess.migrationFailed")}</p><p className="break-words text-book-text-sub">{migrationError}</p><BookButton size="sm" variant="secondary" onClick={async () => { await retryMigration(); await refresh(); }}>{t("common.retry")}</BookButton></div>}
    {error && <p role="alert" className="break-words text-sm text-danger">{error}</p>}
    {loading && !data ? <div role="status" className="flex items-center gap-2 py-8 text-sm text-book-text-muted"><LoadingSpinner size="sm" />{t("common.loading")}</div> : !provider || !data ? <p className="py-8 text-sm text-book-text-muted">{t("modelAccess.noProviders")}</p> : <div className="grid min-h-0 flex-1 gap-4 lg:grid-cols-[11rem_minmax(0,1fr)] lg:grid-rows-[minmax(0,1fr)]">
      <nav aria-label={t("modelAccess.providers")} className="custom-scrollbar flex flex-wrap content-start gap-1 border-b border-book-border/50 pb-3 lg:min-h-0 lg:flex-col lg:flex-nowrap lg:overflow-y-auto lg:border-b-0 lg:border-r lg:pb-0 lg:pr-3">
        {data.catalog.providers.map((item) => <button type="button" key={item.id} aria-current={item.id === provider.id ? "true" : undefined} onClick={() => { setProviderId(item.id); setConnectionId(""); }} className={`min-h-9 min-w-0 shrink-0 rounded-md px-3 py-2 text-left text-sm ${item.id === provider.id ? "bg-book-primary/10 font-semibold text-book-primary" : "text-book-text-sub hover:bg-book-bg-paper"}`}>
          <span className="break-words">{item.name}</span>{!item.enabled && <span className="ml-1 text-xs text-book-text-muted">{t("modelAccess.disabled")}</span>}
        </button>)}
      </nav>
      <section className="custom-scrollbar min-w-0 space-y-5 lg:min-h-0 lg:overflow-y-auto lg:pr-2">
        <div className="flex flex-wrap items-end gap-3">
          <div className="min-w-0 flex-1"><FormField label={`${provider.name} · ${t("modelAccess.connections")}`}><ThemedSelect value={activeConnectionId} disabled={!connections.length && !local} onChange={setConnectionId}>
            {!connections.length && !local && <option value="local">{t("modelAccess.selectConnection")}</option>}
            {connections.map((connection) => <option key={connection.id} value={connection.id}>{connection.name}</option>)}
            {local && <option value="local">{t("modelAccess.localService")}</option>}
          </ThemedSelect></FormField></div>
          <BookButton variant="secondary" disabled={!provider.enabled || busy} onClick={() => setDialog({ type: "connection" })}>{t("modelAccess.addConnection")}</BookButton>
        </div>
        {currentConnection ? <div className="flex flex-wrap items-center justify-between gap-2 border-b border-book-border/40 pb-3 text-xs text-book-text-sub">
          <div className="min-w-0 space-y-1"><p className="break-all">{currentConnection.base_url}</p><p>{t(currentConnection.has_api_key ? "modelAccess.keySaved" : "modelAccess.keyMissing")}</p></div>
          <div className="flex gap-2"><BookButton size="sm" variant="ghost" disabled={busy} onClick={() => setDialog({ type: "connection", connection: currentConnection })}>{t("common.edit")}</BookButton><BookButton size="sm" variant="ghost" disabled={busy} onClick={async () => {
            if (await confirmDialog({ title: t("common.delete"), message: t("modelAccess.removeMessage", { name: currentConnection.name }), dialogType: "warning" })) await perform(() => deleteProviderConnection({ scope, connection_id: currentConnection.id, expected_revision: currentConnection.revision }));
          }}>{t("common.delete")}</BookButton></div>
        </div> : !local && <p className="text-sm text-book-text-muted">{t("modelAccess.noConnections")}</p>}
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div role="group" aria-label={t("modelAccess.models")} className="flex flex-wrap gap-1">{supportedKinds.map((item) => <BookButton key={item} aria-pressed={item === activeKind} variant={item === activeKind ? "secondary" : "ghost"} onClick={() => setKind(item)}>{t(`modelAccess.${item}`)}</BookButton>)}</div>
          {!hasPresets && <BookButton disabled={!canAddModel || busy} onClick={() => setDialog({ type: "model" })}>{t("modelAccess.addModel")}</BookButton>}
        </div>
        <div className="divide-y divide-book-border/40">{!models.length && !availableModels.length && <p className="py-6 text-sm text-book-text-muted">{t("modelAccess.noModels")}</p>}{models.map((model) => {
          const service = provider.services.find((service) => service.id === model.binding.service_id);
          const templateUnbound = model.id === -1 && model.binding.connection_id === null && provider.enabled && service?.enabled;
          return <div key={model.id} className="flex flex-col items-start justify-between gap-3 py-4 sm:flex-row">
          <div className="min-w-0 flex-1"><div className="flex flex-wrap items-center gap-2"><span className="break-words text-sm font-semibold">{model.id === -1 ? t("modelAccess.systemTemplate") : model.name}</span>{model.is_default && <span className="text-xs text-success">{t("modelAccess.default")}</span>}{!model.available && <span className={`text-xs ${templateUnbound ? "text-book-text-sub" : "text-warning"}`}>{t(templateUnbound ? "modelAccess.templateUnbound" : "modelAccess.unavailable")}</span>}</div><p className="mt-1 break-all text-xs text-book-text-sub">{model.model}</p><p className="mt-1 text-xs text-book-text-muted">{service?.name ?? model.binding.service_id}</p>{activeKind === "embedding" && "dimension" in model && model.backend === "fastembed" && <EmbeddingTools model={model} scope={scope} />}</div>
          <div className="flex flex-wrap gap-1">
            {model.id === -1 ? <BookButton size="sm" variant="secondary" disabled={!connections.length || busy || !provider.enabled} onClick={() => setDialog({ type: "template" })}>{t("modelAccess.bindTemplate")}</BookButton> : <>
              <BookButton size="sm" variant="ghost" disabled={model.is_default || busy || !model.available} onClick={() => { void perform(() => selectModelConfig(activeKind, model.id, scope)); }}>{t("modelAccess.selectDefault")}</BookButton>
              <BookButton size="sm" variant="ghost" disabled={busy} onClick={() => setDialog({ type: "model", model })}>{t("common.edit")}</BookButton>
              <BookButton size="sm" variant="ghost" disabled={model.is_default || busy} onClick={async () => { if (await confirmDialog({ title: t("common.delete"), message: t("modelAccess.removeMessage", { name: model.name }), dialogType: "warning" })) await perform(() => deleteModelConfig(activeKind, model.id, scope)); }}>{t("common.delete")}</BookButton>
            </>}
            {activeKind !== "video" && <BookButton size="sm" variant="ghost" disabled={busy || !model.available} onClick={async () => {
              setPreview({ kind: activeKind, id: model.id, data: null }); setPreviewLoading(true);
              try { const result = await previewModelTest(activeKind, model.id, scope); setPreview({ kind: activeKind, id: model.id, data: result }); }
              catch (reason) { setPreview(null); setError(extractErrorMessage(reason, t("modelAccess.loadFailed"))); }
              finally { setPreviewLoading(false); }
            }}>{t("modelAccess.preview")}</BookButton>}
          </div>
        </div>;
        })}{availableModels.map(({ preset, serviceId }) => <article key={preset.model} aria-label={preset.name} className="flex flex-wrap items-center justify-between gap-3 py-4">
          <div className="min-w-0 flex-1"><p className="break-words text-sm font-semibold">{preset.name}</p><p className="mt-1 break-all text-xs text-book-text-sub">{preset.model}</p></div>
          <BookButton size="sm" variant="secondary" disabled={!canAddModel || busy} onClick={() => setDialog({ type: "model", preset, serviceId })}>{t("modelAccess.configureModel")}</BookButton>
        </article>)}</div>
      </section>
      {dialog?.type === "connection" && <ConnectionEditor provider={provider} connection={dialog.connection} modality={activeKind} scope={scope} onClose={() => setDialog(null)} onSaved={(connection) => { setConnectionId(String(connection.id)); saved(); }} />}
      {dialog?.type === "model" && <ModelEditor kind={activeKind} model={dialog.model} preset={dialog.preset} serviceId={dialog.serviceId} provider={provider} connections={connections} adapters={data.catalog.adapters} connectionId={currentConnection?.id.toString() ?? ""} scope={scope} onClose={() => setDialog(null)} onSaved={saved} />}
      {dialog?.type === "template" && <TemplateConnection kind={activeKind} connections={connections} initialId={currentConnection?.id.toString() ?? ""} onClose={() => setDialog(null)} onSaved={saved} />}
      {dialog?.type === "directory" && <ProviderDirectory catalog={data.catalog} onClose={() => setDialog(null)} onChanged={() => { void refresh(); }} />}
    </div>}
    <RequestPreviewModal open={Boolean(preview)} loading={previewLoading} data={preview?.data ?? null} onClose={() => { if (!busy) setPreview(null); }} confirmBusy={busy} confirmLabel={t("modelAccess.test")} onConfirm={preview ? async () => {
      await perform(async () => { if (preview.kind === "embedding") await testEmbeddingConfig(preview.id, scope); else await testModelConfig(preview.kind, preview.id, scope); useToast.getState().addToast(t("modelAccess.testSuccess"), "success"); setPreview(null); });
    } : undefined} />
  </div>;
}

function TemplateConnection({ kind, connections, initialId, onClose, onSaved }: { kind: ModelModality; connections: ProviderConnectionSummary[]; initialId: string; onClose: () => void; onSaved: () => void }) {
  const { t } = useI18n();
  const [connection, setConnection] = useState(initialId);
  return <ConfigurationDialog title={t("modelAccess.templateConnection")} dirty={connection !== initialId} onClose={onClose} onSave={async () => {
    await selectSystemModel({ modality: kind, connection_id: Number(connection) }); onSaved();
  }}><FormField label={t("modelAccess.connection")} required><ThemedSelect value={connection} onChange={setConnection}><option value="" disabled>{t("modelAccess.selectConnection")}</option>{connections.map((connection) => <option key={connection.id} value={connection.id}>{connection.name}</option>)}</ThemedSelect></FormField></ConfigurationDialog>;
}
