import { useEffect, useRef, useState } from "react";
import { contentDocumentGet, contentDocumentList, contentDocumentSave } from "../../../api/prompt";
import type { ContentDocumentDraft, ContentDocumentRecord, ContentDocumentSummary } from "../../../api/generated/host";
import { extractErrorMessage } from "../../../api";
import { BookButton } from "../../../components/ui/BookButton";
import { BookTextarea } from "../../../components/ui/BookInput";
import { Modal } from "../../../components/ui/Modal";
import { confirmDialog } from "../../../components/feedback/ConfirmDialog";
import { useDirty } from "../../../components/navigation/dirtyRegistry";
import { useI18n } from "../../../i18n";
import { isJsonRecord } from "../../../utils/jsonRecord";

const documentDraft = (record: ContentDocumentRecord): string => JSON.stringify({
  producer: record.document.schema.producer, schema: record.document.schema.definition.schema, data: record.document.data,
}, null, 2);

export function PromptDocumentsPanel({ projectId, name, disabled }: { projectId: number; name: string; disabled: boolean }) {
  const { t } = useI18n();
  const [items, setItems] = useState<ContentDocumentSummary[]>([]);
  const [hasMore, setHasMore] = useState(false);
  const [record, setRecord] = useState<ContentDocumentRecord | null>(null);
  const [open, setOpen] = useState(false);
  const [draft, setDraft] = useState("");
  const [savedDraft, setSavedDraft] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const active = useRef(true);
  const pending = useRef(false);
  const dirty = open && draft !== savedDraft;
  const editBase = record && items.reduce((latest, item) =>
    item.producer === record.document.schema.producer && item.scope_key === record.scope_key && item.revision > latest.revision
      ? { id: item.id, revision: item.revision } : latest,
  { id: record.id, revision: record.revision });
  const restoring = record != null && editBase?.id !== record.id;
  useDirty("prompt-content-document", dirty, undefined, () => !pending.current);
  useEffect(() => { active.current = true; return () => { active.current = false; }; }, []);
  const load = async (more = false) => {
    if (pending.current) return;
    pending.current = true; setBusy(true); setError("");
    try {
      const values = await contentDocumentList({ project_id: projectId, producer: name, chapter_id: null, before_id: more ? items.at(-1)?.id ?? null : null });
      if (active.current) {
        setItems((current) => more ? [...current, ...values] : values);
        setHasMore(values.length === 25);
      }
    } catch (failure) { if (active.current) setError(extractErrorMessage(failure, t("settingsPrompt.loadFailed"))); }
    finally { pending.current = false; if (active.current) setBusy(false); }
  };
  const read = async (id: number) => {
    if (pending.current) return;
    pending.current = true; setBusy(true); setError("");
    try {
      const value = await contentDocumentGet(projectId, id);
      if (active.current) { setRecord(value); setDraft(documentDraft(value)); setSavedDraft(documentDraft(value)); setOpen(true); }
    } catch (failure) { if (active.current) setError(extractErrorMessage(failure, t("settingsPrompt.loadFailed"))); }
    finally { pending.current = false; if (active.current) setBusy(false); }
  };
  const close = async () => {
    if (pending.current) return;
    if (dirty && !await confirmDialog({ title: t("common.unsavedChangesTitle"),
      message: t("settingsPrompt.discardDocument"), confirmText: t("common.discardDraft"), dialogType: "warning" })) return;
    setOpen(false);
  };
  const save = async () => {
    if (pending.current) return;
    pending.current = true; setBusy(true); setError("");
    try {
      const value: unknown = JSON.parse(draft);
      if (!isJsonRecord(value) || typeof value.producer !== "string" || !("schema" in value) || !("data" in value)) throw new Error(t("settingsPrompt.invalidDocument"));
      if (value.producer !== name) throw new Error(t("settingsPrompt.documentProducerMismatch"));
      const document: ContentDocumentDraft = { producer: value.producer, schema: value.schema, data: value.data };
      const saved = await contentDocumentSave({ project_id: projectId, document_id: editBase?.id ?? null, expected_revision: editBase?.revision ?? null, document });
      if (active.current) { setRecord(saved); setDraft(documentDraft(saved)); setSavedDraft(documentDraft(saved));
        setItems((current) => [{ id: saved.id, project_id: saved.project_id, producer: saved.document.schema.producer, revision: saved.revision,
          scope_key: saved.scope_key, schema_revision: saved.document.schema.revision, call_key: saved.call_key, chapter_id: saved.chapter_id, created_at: saved.created_at, retired_at: saved.retired_at }, ...current]); }
    } catch (failure) { if (active.current) setError(extractErrorMessage(failure, t("settings.saveFailed"))); }
    finally { pending.current = false; if (active.current) setBusy(false); }
  };
  const exportDocument = () => {
    if (!record) return;
    const url = URL.createObjectURL(new Blob([documentDraft(record)], { type: "application/json" }));
    const link = document.createElement("a"); link.href = url; link.download = `${record.document.schema.producer}-${record.id}.json`; link.click();
    window.setTimeout(() => URL.revokeObjectURL(url), 1000);
  };
  return <details className="min-w-0 border-t border-book-border/40 pt-3 text-small text-book-text-muted">
    <summary className="w-fit cursor-pointer">{t("settingsPrompt.contentDocuments")}</summary>
    <div className="mt-3 grid min-w-0 gap-3">
      <div className="flex flex-wrap gap-2">
        <BookButton variant="ghost" size="sm" disabled={disabled || busy} onClick={() => void load()}>{t("settingsPrompt.loadDocuments")}</BookButton>
        <BookButton variant="ghost" size="sm" disabled={disabled || busy} onClick={() => {
          const initial = JSON.stringify({ producer: name, schema: { type: "object", properties: {} }, data: {} }, null, 2);
          setRecord(null); setDraft(initial); setSavedDraft(initial); setError(""); setOpen(true);
        }}>{t("settingsPrompt.importDocument")}</BookButton>
      </div>
      {error && !open && <p role="alert" className="break-words text-error">{error}</p>}
      {items.map((item) => <BookButton key={item.id} variant="ghost" size="sm" disabled={disabled || busy} onClick={() => void read(item.id)}>
        {t("settingsPrompt.documentVersion", { id: item.id, version: item.revision })} · {new Date(item.created_at).toLocaleString()}
        {item.retired_at && ` · ${t("settingsPrompt.retiredDocument")}`}
      </BookButton>)}
      {hasMore && <BookButton variant="ghost" size="sm" disabled={disabled || busy} onClick={() => void load(true)}>{t("settingsPrompt.loadMoreDocuments")}</BookButton>}
    </div>
    <Modal isOpen={open} onClose={() => void close()} title={t("settingsPrompt.contentDocuments")} maxWidthClassName="max-w-4xl"
      footer={<>
        {record && <BookButton variant="ghost" disabled={busy} onClick={exportDocument}>{t("settingsPrompt.exportDocument")}</BookButton>}
        <BookButton variant="ghost" disabled={busy} onClick={() => void close()}>{t("common.close")}</BookButton>
        <BookButton disabled={busy || (record != null && !dirty && !restoring)} onClick={() => void save()}>
          {t(restoring ? "settingsPrompt.restoreDocumentVersion" : "settingsPrompt.saveDocumentVersion")}
        </BookButton>
      </>}>
      <div className="grid min-w-0 gap-3">
        {record && <p className="break-words text-small text-book-text-muted">{t("settingsPrompt.documentVersion", { id: record.id, version: record.revision })}</p>}
        <BookTextarea label={t("settingsPrompt.documentDataAndSchema")} value={draft} disabled={busy} spellCheck={false} rows={22}
          className="min-w-0 resize-y font-mono text-small" onChange={(event) => setDraft(event.target.value)} />
        {error && <p role="alert" className="break-words text-error">{error}</p>}
      </div>
    </Modal>
  </details>;
}
