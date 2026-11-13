import { useState } from "react";
import { BookInput } from "../../../components/ui/BookInput";
import { ThemedSelect } from "../../../components/ui/ThemedSelect";
import { FormField } from "../config-list/FormField";
import { ConfigurationDialog } from "./ConfigurationDialog";
import { createProviderConnection, updateProviderConnection, listProviderConnections } from "../../../api/providerAccess";
import { rebaseDraft } from "./rebaseDraft";
import { confirmDialog } from "../../../components/feedback/ConfirmDialog";
import type { ConfigScope, ModelModality, ModelProvider, ProviderConnectionSummary } from "../../../api/generated/config";
import { useI18n } from "../../../i18n";

export function ConnectionEditor({ provider, connection, scope, modality, onClose, onSaved }: {
  provider: ModelProvider; connection?: ProviderConnectionSummary; scope: ConfigScope; modality?: ModelModality;
  onClose: () => void; onSaved: (connection: ProviderConnectionSummary) => void;
}) {
  const { t } = useI18n();
  const service = provider.services.find((item) => item.enabled && (!modality || (modality === "llm" ? item.adapter.startsWith("llm-") : item.adapter.includes(modality))) && item.default_base_url) ?? provider.services.find((item) => item.enabled && item.default_base_url);
  const initial = { name: connection?.name ?? provider.name, address: connection?.base_url ?? service?.default_base_url ?? "", key: "", action: connection ? "keep" : "replace" };
  const [form, setForm] = useState(initial);
  const [baseline, setBaseline] = useState(initial);
  const [revision, setRevision] = useState(connection?.revision ?? 1);
  return <ConfigurationDialog title={t(connection ? "modelAccess.editConnection" : "modelAccess.addConnection")} dirty={JSON.stringify(form) !== JSON.stringify(baseline)} onClose={onClose} onReload={connection ? async () => {
    const current = (await listProviderConnections(scope)).find((item) => item.id === connection.id);
    if (!current) throw new Error(t("modelAccess.connectionDeleted"));
    const latest = { name: current.name, address: current.base_url, key: "", action: "keep" };
    const rebased = rebaseDraft(baseline, form, latest);
    const credentialConflict = form.action !== "keep" && current.revision !== revision;
    if ((rebased.conflicting || credentialConflict) && !await confirmDialog({ title: t("common.unsavedChangesTitle"), message: t(credentialConflict ? "modelAccess.overwriteCredential" : "modelAccess.overwriteConflict"), dialogType: "warning" })) return false;
    setBaseline(latest); setForm(rebased.draft); setRevision(current.revision);
    return true;
  } : undefined} onSave={async () => {
    const saved = connection
      ? await updateProviderConnection({ connection_id: connection.id, expected_revision: revision, scope, name: form.name, base_url: form.address,
        credential: form.action === "keep" ? { action: "keep" } : form.action === "clear" ? { action: "clear" } : { action: "replace", api_key: form.key },
      })
      : await createProviderConnection({ provider_id: provider.id, scope, name: form.name, base_url: form.address, api_key: form.key.trim() || null });
    onSaved(saved);
  }}>
    <p className="text-sm font-semibold text-book-text-main">{provider.name}</p>
    <FormField label={t("modelAccess.name")} required><BookInput required value={form.name} onChange={(event) => setForm({ ...form, name: event.target.value })} /></FormField>
    <FormField label={t("modelAccess.address")} required><BookInput type="url" required spellCheck={false} autoComplete="url" value={form.address} onChange={(event) => setForm({ ...form, address: event.target.value })} /></FormField>
    {connection && <FormField label={t("modelAccess.credentialAction")}><ThemedSelect value={form.action} onChange={(action) => setForm({ ...form, action })}>
      <option value="keep">{t("modelAccess.keepKey")}</option><option value="replace">{t("modelAccess.replaceKey")}</option><option value="clear">{t("modelAccess.clearKey")}</option>
    </ThemedSelect></FormField>}
    {form.action === "replace" && <FormField label={t("modelAccess.key")}><BookInput type="password" autoComplete="new-password" spellCheck={false} required={Boolean(connection)} value={form.key} onChange={(event) => setForm({ ...form, key: event.target.value })} /></FormField>}
  </ConfigurationDialog>;
}
