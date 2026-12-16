import { useEffect, useRef, useState } from "react";
import { promptProjectHistory } from "../../../api/prompt";
import type { ProjectPromptRevisionSummary } from "../../../api/generated/host";
import { extractErrorMessage } from "../../../api";
import { BookButton } from "../../../components/ui/BookButton";
import { BookTextarea } from "../../../components/ui/BookInput";
import { ThemedSelect } from "../../../components/ui/ThemedSelect";
import { confirmDialog } from "../../../components/feedback/ConfirmDialog";
import { useI18n } from "../../../i18n";

export function PromptProjectHistoryPanel({ projectId, name, disabled, dirty, onRestore }: {
  projectId: number; name: string; disabled: boolean; dirty: boolean; onRestore: (draft: string) => void;
}) {
  const { t } = useI18n();
  const [items, setItems] = useState<ProjectPromptRevisionSummary[]>([]);
  const [selected, setSelected] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const active = useRef(true);
  const pending = useRef(false);
  useEffect(() => { active.current = true; return () => { active.current = false; }; }, []);
  const current = items.find((item) => String(item.id) === selected);
  const load = async () => {
    if (pending.current) return;
    pending.current = true; setBusy(true); setError("");
    try {
      const values = await promptProjectHistory(projectId, name);
      if (active.current) { setItems(values); setSelected(String(values[0]?.id ?? "")); }
    } catch (failure) { if (active.current) setError(extractErrorMessage(failure, t("settingsPrompt.historyFailed"))); }
    finally { pending.current = false; if (active.current) setBusy(false); }
  };
  const restore = async () => {
    if (!current || pending.current) return;
    if (dirty && !await confirmDialog({ title: t("common.unsavedChangesTitle"), message: t("settingsPrompt.replaceDraftFromHistory"),
      confirmText: t("common.discardDraft"), dialogType: "warning" })) return;
    if (active.current) onRestore(JSON.stringify(current.definition, null, 2));
  };
  return <details className="min-w-0 border-t border-book-border/40 pt-3 text-small text-book-text-muted">
    <summary className="w-fit cursor-pointer">{t("settingsPrompt.projectVersionHistory")}</summary>
    <div className="mt-3 grid min-w-0 gap-3">
      <div className="flex min-w-0 flex-wrap gap-2">
        <BookButton variant="ghost" size="sm" disabled={disabled || busy} onClick={() => void load()}>{t("settingsPrompt.loadComparison")}</BookButton>
        {items.length > 0 && <ThemedSelect aria-label={t("settingsPrompt.previousVersion")} value={selected} disabled={disabled || busy} onChange={setSelected}>
          {items.map((item) => <option key={item.id} value={item.id}>
            {new Date(item.timestamp).toLocaleString()} · {item.author} · {t(item.is_override ? "settingsPrompt.projectConfiguration" : "settingsPrompt.globalSnapshot")}
          </option>)}
        </ThemedSelect>}
      </div>
      {error && <p role="alert" className="break-words text-error">{error}</p>}
      {current && <>
        <BookTextarea label={t("settingsPrompt.savedDefinition")} value={JSON.stringify(current.definition, null, 2)} readOnly rows={12} className="resize-y font-mono text-small" />
        <BookButton variant="ghost" size="sm" disabled={disabled || busy} onClick={() => void restore()}>{t("settingsPrompt.loadVersionAsDraft")}</BookButton>
      </>}
    </div>
  </details>;
}
