import React, { useRef } from "react";
import { ArrowDown, ArrowUp, Trash2 } from "lucide-react";
import type { PromptAssemblyBlock, PromptAssemblySummary, PromptAssemblyTemplateSource } from "../../../api/generated/host";
import { BookButton } from "../../../components/ui/BookButton";
import { ThemedSelect } from "../../../components/ui/ThemedSelect";
import { useI18n } from "../../../i18n";

export const PromptSectionEditor: React.FC<{
  block: PromptAssemblyBlock;
  index: number;
  count: number;
  summary: PromptAssemblySummary;
  source?: PromptAssemblyTemplateSource;
  projectContextEnabled: boolean;
  disabled: boolean;
  onChange: (update: Partial<PromptAssemblyBlock>) => void;
  onMove: (offset: -1 | 1) => void;
  onDelete: () => void;
  onConvert?: () => void;
}> = ({ block, index, count, summary, source, projectContextEnabled, disabled, onChange, onMove, onDelete, onConvert }) => {
  const { t } = useI18n();
  const contentRef = useRef<HTMLTextAreaElement>(null);
  const variables = [...summary.variables, ...(projectContextEnabled ? summary.project_context_variables : [])];
  const actionClass = "a4n-touch-target inline-flex size-9 shrink-0 items-center justify-center rounded border border-book-border/45 text-book-text-muted disabled:opacity-40";
  return <article id={`prompt-section-${block.id}`} className={`min-w-0 rounded-md border border-book-border/45 p-3 ${block.enabled ? "" : "opacity-60"}`} aria-label={t("settingsPrompt.promptSectionNumber", { number: index + 1 })}>
    <header className="mb-3 flex min-w-0 flex-wrap items-center justify-between gap-2">
      <label className="flex min-w-0 items-center gap-2 text-small text-book-text-sub">
        <input type="checkbox" checked={block.enabled} disabled={disabled} onChange={(event) => onChange({ enabled: event.target.checked })} />
        <span>{t("settingsPrompt.promptSectionNumber", { number: index + 1 })}</span>
        <span className="text-caption text-book-text-muted">{t(block.enabled ? "settingsPrompt.sectionEnabled" : "settingsPrompt.sectionDisabled")}</span>
      </label>
      <div className="flex items-center gap-1">
        <button type="button" className={actionClass} title={t("settingsPrompt.assemblyMoveUp")} aria-label={t("settingsPrompt.assemblyMoveUp")} disabled={disabled || index === 0} onClick={() => onMove(-1)}><ArrowUp size={14} /></button>
        <button type="button" className={actionClass} title={t("settingsPrompt.assemblyMoveDown")} aria-label={t("settingsPrompt.assemblyMoveDown")} disabled={disabled || index === count - 1} onClick={() => onMove(1)}><ArrowDown size={14} /></button>
        <button type="button" className={`${actionClass} text-error`} title={t("settingsPrompt.assemblyDelete")} aria-label={t("settingsPrompt.assemblyDelete")} disabled={disabled} onClick={onDelete}><Trash2 size={14} /></button>
      </div>
    </header>
    <label className="grid min-w-0 gap-1 text-small text-book-text-sub">
      <span>{t("settingsPrompt.sectionName")}</span>
      <input className="pyqt-input min-w-0 w-full" value={block.title} maxLength={120} disabled={disabled}
        placeholder={source?.title ?? t("settingsPrompt.sectionNamePlaceholder")} onChange={(event) => onChange({ title: event.target.value })} />
    </label>
    {block.kind === "template" ? <div className="mt-3 grid min-w-0 gap-2">
      <label className="grid min-w-0 gap-1 text-small text-book-text-sub"><span>{t("settingsPrompt.sectionSource")}</span>
        <ThemedSelect value={block.value} disabled={disabled} onChange={(value) => onChange({ value })} aria-label={t("settingsPrompt.sectionSource")}>
          {summary.available_templates.map((item) => <option key={item.name} value={item.name}>{item.title || item.name}</option>)}
        </ThemedSelect>
      </label>
      <BookButton variant="secondary" size="sm" className="justify-self-start" onClick={onConvert} disabled={disabled || !source}>{t("settingsPrompt.editAsSections")}</BookButton>
      {source && <details className="min-w-0 text-small text-book-text-muted"><summary className="cursor-pointer">{t("settingsPrompt.viewOriginalContent")}</summary>
        <pre className="mt-2 max-h-64 overflow-auto whitespace-pre-wrap break-words text-small [overflow-wrap:anywhere]">{source.content}</pre>
      </details>}
    </div> : block.kind === "variable" ? <label className="mt-3 grid min-w-0 gap-1 text-small text-book-text-sub">
      <span>{t("settingsPrompt.assemblyVariableSelect")}</span>
      <ThemedSelect value={block.value} disabled={disabled} onChange={(value) => onChange({ value })} aria-label={t("settingsPrompt.assemblyVariableSelect")}>
        {variables.map((variable) => <option key={variable} value={variable}>{variable}</option>)}
      </ThemedSelect>
    </label> : <div className="mt-3 grid min-w-0 gap-2">
      <label className="grid min-w-0 gap-1 text-small text-book-text-sub">
        <span>{t("settingsPrompt.sectionContent")}</span>
        <textarea ref={contentRef} className="pyqt-input min-h-40 min-w-0 w-full resize-y leading-relaxed" value={block.value} disabled={disabled}
          onChange={(event) => onChange({ value: event.target.value })} placeholder={t("settingsPrompt.sectionContentPlaceholder")} />
      </label>
      {variables.length > 0 && <ThemedSelect value="" disabled={disabled} className="justify-self-start max-w-full" aria-label={t("settingsPrompt.insertPromptData")}
        onChange={(variable) => {
          const textarea = contentRef.current;
          const start = textarea?.selectionStart ?? block.value.length;
          const end = textarea?.selectionEnd ?? start;
          const inserted = `{{ ${variable} }}`;
          onChange({ value: block.value.slice(0, start) + inserted + block.value.slice(end) });
          requestAnimationFrame(() => { textarea?.focus(); textarea?.setSelectionRange(start + inserted.length, start + inserted.length); });
        }}>
        <option value="" disabled>{t("settingsPrompt.insertPromptData")}</option>
        {variables.map((variable) => <option key={variable} value={variable}>{variable}</option>)}
      </ThemedSelect>}
    </div>}
  </article>;
};
