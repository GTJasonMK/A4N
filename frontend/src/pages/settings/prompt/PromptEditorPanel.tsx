import React from "react";
import { RotateCcw, Save } from "lucide-react";
import type { PromptEntry } from "../../../api/prompt";
import { BookButton } from "../../../components/ui/BookButton";
import { LoadingSpinner } from "../../../components/ui/LoadingSpinner";
import { useI18n } from "../../../i18n";
import { PromptParagraphEditor } from "./PromptParagraphEditor";

interface PromptEditorPanelProps {
  prompt: PromptEntry | null;
  draft: string;
  dirty: boolean;
  saving: boolean;
  resetting: boolean;
  mutationBusy: boolean;
  onDraftChange: (content: string) => void;
  onSave: () => void;
  onReset: () => void;
}

export const PromptEditorPanel: React.FC<PromptEditorPanelProps> = ({
  prompt, draft, dirty, saving, resetting, mutationBusy, onDraftChange, onSave, onReset,
}) => {
  const { t } = useI18n();
  return <div className="flex min-h-0 min-w-0 flex-col" data-prompt-editor>
    {!prompt ? <p className="py-8 text-small text-book-text-muted">{t("settingsPrompt.editorEmpty")}</p> : <>
      <header className="mb-4 flex min-w-0 shrink-0 flex-wrap items-start gap-3 border-b border-book-border/40 pb-3 pt-1">
        <div className="min-w-0 basis-full md:basis-auto md:flex-1">
          <h3 className="break-words text-base font-semibold text-book-text-main">{prompt.title}</h3>
          <p className="mt-1 text-small leading-relaxed text-book-text-muted">{prompt.description}</p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          {prompt.is_modified && <BookButton variant="ghost" size="sm" onClick={onReset} disabled={mutationBusy}>
            {resetting ? <LoadingSpinner size="sm" /> : <RotateCcw size={14} aria-hidden="true" />}{t("settingsPrompt.restoreDefault")}
          </BookButton>}
          <BookButton variant="primary" size="sm" onClick={onSave} disabled={mutationBusy || !dirty || !draft.trim()}>
            {saving ? <LoadingSpinner size="sm" /> : <Save size={14} aria-hidden="true" />}{t("common.save")}
          </BookButton>
        </div>
        <span role="status" className="w-full text-caption text-book-text-muted">{saving ? t("settingsPrompt.saving") : dirty ? t("settingsPrompt.unsaved") : t("settingsPrompt.savedState")}</span>
      </header>
      <div className="min-h-0 md:overflow-y-auto custom-scrollbar">
        <PromptParagraphEditor key={prompt.name} value={draft} disabled={mutationBusy && !saving && !resetting} onChange={onDraftChange} />
      </div>
    </>}
  </div>;
};
