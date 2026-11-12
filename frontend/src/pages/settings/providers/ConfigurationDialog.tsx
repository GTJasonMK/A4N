import React, { useId, useState } from "react";
import { Modal } from "../../../components/ui/Modal";
import { BookButton } from "../../../components/ui/BookButton";
import { useDirty } from "../../../components/navigation/dirtyRegistry";
import { confirmDialog } from "../../../components/feedback/ConfirmDialog";
import { extractErrorMessage } from "../../../api";
import { useI18n } from "../../../i18n";

export function ConfigurationDialog({ title, dirty, onClose, onSave, onReload, children }: {
  title: string;
  dirty: boolean;
  onClose: () => void;
  onSave: () => Promise<void>;
  onReload?: () => Promise<boolean>;
  children: React.ReactNode;
}) {
  const { t } = useI18n();
  const id = useId();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [reloaded, setReloaded] = useState(false);
  useDirty(`provider-form:${id}`, dirty || busy, onClose, () => !busy);
  const close = async () => {
    if (busy) return;
    if (dirty && !await confirmDialog({ title: t("common.unsavedChangesTitle"), message: t("common.unsavedChangesMessage", { name: title, action: t("common.close") }), confirmText: t("common.discardDraft"), dialogType: "warning" })) return;
    onClose();
  };
  return <Modal isOpen title={title} onClose={() => { void close(); }} closeOnBackdrop={!busy} closeOnEscape={!busy} maxWidthClassName="max-w-2xl" footer={<>
    <BookButton variant="ghost" disabled={busy} onClick={() => { void close(); }}>{t("common.cancel")}</BookButton>
    {error && onReload && <BookButton variant="secondary" disabled={busy} onClick={() => {
      setBusy(true);
      void onReload().then((changed) => { if (changed) { setError(null); setReloaded(true); } }).catch((reason) => setError(extractErrorMessage(reason, t("modelAccess.loadFailed")))).finally(() => setBusy(false));
    }}>{t("modelAccess.refresh")}</BookButton>}
    <BookButton type="submit" form={id} disabled={busy}>{busy ? t("common.loading") : t("common.save")}</BookButton>
  </>}>
    <form id={id} onSubmit={(event) => {
      event.preventDefault();
      setError(null);
      setReloaded(false);
      setBusy(true);
      void onSave().catch((reason) => setError(extractErrorMessage(reason, t("modelAccess.saveFailed")))).finally(() => setBusy(false));
    }}>
      {error && <p role="alert" className="mb-4 break-words text-sm text-danger">{error}</p>}
      {reloaded && <p role="status" className="mb-4 text-sm text-book-text-sub">{t("modelAccess.draftRebased")}</p>}
      <fieldset disabled={busy} className="min-w-0 space-y-4">{children}</fieldset>
    </form>
  </Modal>;
}
