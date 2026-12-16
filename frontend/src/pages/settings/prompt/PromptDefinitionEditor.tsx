import React, { useId, useMemo, useState } from "react";
import { ArrowDown, ArrowUp, Plus, RotateCcw, Trash2 } from "lucide-react";
import type { PromptDefinition, PromptEntrySummary, PromptMessageRole, PromptRegion, PromptRegionKind, PromptOutputDefinition } from "../../../api/generated/host";
import { BookButton, BookIconButton } from "../../../components/ui/BookButton";
import { BookInput, BookTextarea } from "../../../components/ui/BookInput";
import { SegmentedControl } from "../../../components/ui/SegmentedControl";
import { useI18n } from "../../../i18n";
import { addPromptRegion, movePromptMessage, movePromptRegion, parsePromptDefinitionDraft, removePromptRegion } from "./promptDefinitionDraft";
import { PromptPreviewPanel } from "./PromptPreviewPanel";
import { PromptOutputPanel } from "./PromptOutputPanel";
import { confirmDialog } from "../../../components/feedback/ConfirmDialog";

const kinds: PromptRegionKind[] = ["goal", "method", "style", "reference", "task", "output", "example"];

export const PromptDefinitionEditor: React.FC<{
  projectId: number | null;
  value: string;
  name: string;
  prompts: PromptEntrySummary[];
  onOpenPrompt: (name: string) => void;
  defaults: PromptDefinition;
  outputDefinitions: PromptOutputDefinition[];
  disabled: boolean;
  onChange: (value: string) => void;
}> = ({ projectId, value, name, prompts, onOpenPrompt, defaults, outputDefinitions, disabled, onChange }) => {
  const { t } = useI18n();
  const editorId = useId();
  const [view, setView] = useState<"regions" | "request" | "preview">("regions");
  const [newKind, setNewKind] = useState<PromptRegionKind>("method");
  const parsed = useMemo(() => {
    try { return { definition: parsePromptDefinitionDraft(value), error: "" }; }
    catch (error) { return { definition: null, error: error instanceof Error ? error.message : String(error) }; }
  }, [value]);
  const definition = parsed.definition;
  const write = (next: PromptDefinition) => onChange(JSON.stringify(next, null, 2));
  const updateRegion = (id: string, patch: Partial<PromptRegion>) => {
    if (definition) write({ ...definition, regions: definition.regions.map((region) => region.id === id ? { ...region, ...patch } : region) });
  };
  const deleteRegion = async (region: PromptRegion) => {
    if (!definition || !await confirmDialog({ title: t("settingsPrompt.deleteRegion", { name: region.title }),
      message: t("settingsPrompt.deleteRegionMessage", { name: region.title }), confirmText: t("common.delete"), dialogType: "warning" })) return;
    write(removePromptRegion(definition, region.id));
  };
  const restoreRegion = async (region: PromptRegion, original: PromptRegion) => {
    if (!await confirmDialog({ title: t("settingsPrompt.restoreRegion", { name: region.title }),
      message: t("settingsPrompt.restoreRegionMessage", { name: region.title }), confirmText: t("common.reset"), dialogType: "warning" })) return;
    updateRegion(region.id, { content: original.content, enabled: original.enabled, title: original.title, kind: original.kind });
  };
  const regionOrder = definition ? [
    ...definition.messages.flatMap((message) => message.source.kind === "regions" ? message.source.region_ids : []),
    ...definition.regions.map((region) => region.id),
  ] : [];
  const regions = [...new Set(regionOrder)].flatMap((id) => definition?.regions.filter((region) => region.id === id) ?? []);

  return <div className="grid min-w-0 gap-4" data-prompt-definition>
    <SegmentedControl ariaLabel={t("settingsPrompt.editorView")} value={view} onChange={setView}
      className="w-fit max-w-full flex-wrap" options={[
        { id: "regions", label: t("settingsPrompt.regionView"), disabled: !definition },
        { id: "request", label: t("settingsPrompt.requestView") },
        { id: "preview", label: t("settingsPrompt.previewView"), disabled: !definition },
      ]} />
    {parsed.error && <div role="alert" className="break-words text-small text-error">
      {t("settingsPrompt.invalidDefinition")}: {parsed.error}
    </div>}
    {definition && <PromptOutputPanel definition={definition} outputs={outputDefinitions} />}
    {view === "preview" && definition ? <PromptPreviewPanel projectId={projectId} name={name} draft={value} outputs={outputDefinitions} disabled={disabled} /> : (view === "request" || !definition) ? <BookTextarea
      label={t("settingsPrompt.requestDefinition")} value={value} disabled={disabled}
      onChange={(event) => onChange(event.target.value)} spellCheck={false}
      className="min-h-[28rem] resize-y font-mono text-small leading-relaxed" data-prompt-request-draft
    /> : <>
      {definition.imports.length > 0 && <details className="min-w-0 border-b border-book-border/40 pb-3 text-small text-book-text-muted">
        <summary className="w-fit cursor-pointer">{t("settingsPrompt.sharedRegions", { count: definition.imports.length })}</summary>
        <div className="mt-2 grid gap-2">
          {definition.imports.map((item) => <div key={item.id} className="flex min-w-0 flex-wrap items-center justify-between gap-2">
            <span className="min-w-0 break-words">{prompts.find((prompt) => prompt.name === item.prompt_name)?.title || item.prompt_name}</span>
            <BookButton variant="ghost" size="sm" disabled={disabled} onClick={() => onOpenPrompt(item.prompt_name)}>{t("settingsPrompt.openSharedPrompt")}</BookButton>
          </div>)}
        </div>
      </details>}
      {definition.request_kind === "chat" && <div className="grid min-w-0 grid-cols-2 gap-3"><details className="min-w-0 border-b border-book-border/40 pb-3 text-small text-book-text-muted open:col-span-2">
        <summary className="w-fit cursor-pointer">{t("settingsPrompt.messageLayout")}</summary>
        <div className="mt-3 grid min-w-0 gap-3">
          {definition.messages.map((message, index) => <div key={message.id} className="grid min-w-0 grid-cols-[minmax(0,1fr)_auto] items-center gap-2" data-prompt-message={message.id}>
            <div className="grid min-w-0 gap-1">
              <label className="grid gap-1 text-xs text-book-text-sub">{t("settingsPrompt.messageRole", { count: index + 1 })}
                <select className="pyqt-input w-full" disabled={disabled || message.source.kind === "history"} value={message.role || ""}
                  onChange={(event) => write({ ...definition, messages: definition.messages.map((item) => item.id === message.id
                    ? { ...item, role: event.target.value as PromptMessageRole } : item) })}>
                  {message.source.kind === "history" ? <option value="">{t("settingsPrompt.originalHistoryRoles")}</option>
                    : ["system", "user", "assistant"].map((role) => <option key={role} value={role}>{role}</option>)}
                </select>
              </label>
              <span className="break-words text-caption">{message.source.kind === "input" ? t("settingsPrompt.boundTaskInput")
                : message.source.kind === "history" ? t("settingsPrompt.boundHistory")
                  : message.source.region_ids.map((id) => definition.regions.find((region) => region.id === id)?.title || id).join("、")}</span>
            </div>
            <div className="flex gap-1">
              <BookIconButton label={t("settingsPrompt.moveMessageUp", { count: index + 1 })} disabled={disabled || index === 0}
                onClick={() => write(movePromptMessage(definition, message.id, -1))}><ArrowUp size={15} aria-hidden="true" /></BookIconButton>
              <BookIconButton label={t("settingsPrompt.moveMessageDown", { count: index + 1 })} disabled={disabled || index === definition.messages.length - 1}
                onClick={() => write(movePromptMessage(definition, message.id, 1))}><ArrowDown size={15} aria-hidden="true" /></BookIconButton>
            </div>
          </div>)}
        </div>
      </details>
      <details className="min-w-0 border-b border-book-border/40 pb-3 text-small text-book-text-muted open:col-span-2">
        <summary className="w-fit cursor-pointer">{t("settingsPrompt.generationParameters")}</summary>
        <div className="mt-3 grid min-w-0 gap-3 sm:grid-cols-2">
          <BookInput label={t("settingsPrompt.temperature")} type="number" min={0} max={2} step={0.1} value={definition.parameters.temperature ?? ""}
            disabled={disabled} onChange={(event) => write({ ...definition, parameters: { ...definition.parameters,
              temperature: event.target.value === "" ? null : Number(event.target.value) } })} />
          <BookInput label={t("settingsPrompt.maxOutputTokens")} type="number" min={1} step={1} value={definition.parameters.max_output_tokens ?? ""}
            disabled={disabled} onChange={(event) => write({ ...definition, parameters: { ...definition.parameters,
              max_output_tokens: event.target.value === "" ? null : Number(event.target.value) } })} />
        </div>
      </details></div>}
      {regions.map((region) => {
        const message = definition.messages.find((item) => item.source.kind === "regions" && item.source.region_ids.includes(region.id));
        const ids = definition.request_kind === "component" ? definition.regions.map((region) => region.id)
          : message?.source.kind === "regions" ? message.source.region_ids : [];
        const index = ids.indexOf(region.id);
        const original = defaults.regions.find((item) => item.id === region.id);
        const contentId = `${editorId}-${region.id}`;
        return <section key={region.id} className="grid min-w-0 gap-2 border-b border-book-border/40 pb-5" data-prompt-region={region.id}>
          <div className="flex min-w-0 flex-wrap items-center gap-2">
            <input type="checkbox" checked={region.enabled} disabled={disabled}
              aria-label={t("settingsPrompt.enableRegion", { name: region.title })}
              onChange={(event) => updateRegion(region.id, { enabled: event.target.checked })} />
            <label htmlFor={contentId} className="min-w-0 flex-1 break-words text-sm font-semibold text-book-text-main">{region.title}</label>
            <div className="ml-auto flex shrink-0 gap-1">
              {original && <BookIconButton label={t("settingsPrompt.restoreRegion", { name: region.title })} disabled={disabled}
                onClick={() => void restoreRegion(region, original)}>
                <RotateCcw size={15} aria-hidden="true" />
              </BookIconButton>}
              <BookIconButton label={t("settingsPrompt.moveRegionUp", { name: region.title })} disabled={disabled || index <= 0}
                onClick={() => write(movePromptRegion(definition, region.id, -1))}><ArrowUp size={15} aria-hidden="true" /></BookIconButton>
              <BookIconButton label={t("settingsPrompt.moveRegionDown", { name: region.title })} disabled={disabled || index < 0 || index === ids.length - 1}
                onClick={() => write(movePromptRegion(definition, region.id, 1))}><ArrowDown size={15} aria-hidden="true" /></BookIconButton>
              <BookIconButton label={t("settingsPrompt.deleteRegion", { name: region.title })} disabled={disabled} className="text-error"
                onClick={() => void deleteRegion(region)}><Trash2 size={15} aria-hidden="true" /></BookIconButton>
            </div>
          </div>
          <BookTextarea id={contentId} value={region.content} disabled={disabled} spellCheck={false}
            rows={Math.min(18, Math.max(4, region.content.split("\n").length + 1))}
            onChange={(event) => updateRegion(region.id, { content: event.target.value })}
            className="min-h-28 resize-y text-sm leading-relaxed" />
          <details className="min-w-0 text-small text-book-text-muted">
            <summary className="w-fit cursor-pointer">{t("settingsPrompt.regionProperties")}</summary>
            <div className="mt-2 grid min-w-0 gap-3 sm:grid-cols-2">
              <BookInput label={t("settingsPrompt.regionName")} value={region.title} disabled={disabled}
                onChange={(event) => updateRegion(region.id, { title: event.target.value })} />
              <label className="grid gap-1 text-xs text-book-text-sub">{t("settingsPrompt.regionKind")}
                <select className="pyqt-input w-full" value={region.kind} disabled={disabled}
                  onChange={(event) => updateRegion(region.id, { kind: event.target.value as PromptRegionKind })}>
                  {kinds.map((kind) => <option key={kind} value={kind}>{t(`settingsPrompt.region_${kind}`)}</option>)}
                </select>
              </label>
            </div>
          </details>
        </section>;
      })}
      <div className="flex min-w-0 flex-wrap items-center gap-2">
        <select aria-label={t("settingsPrompt.regionKind")} className="pyqt-input min-w-0 max-w-full" value={newKind}
          disabled={disabled} onChange={(event) => setNewKind(event.target.value as PromptRegionKind)}>
          {kinds.map((kind) => <option key={kind} value={kind}>{t(`settingsPrompt.region_${kind}`)}</option>)}
        </select>
        <BookButton variant="secondary" disabled={disabled} onClick={() => write(addPromptRegion(definition, newKind, t(`settingsPrompt.region_${newKind}`)))}>
          <Plus size={15} aria-hidden="true" />{t("settingsPrompt.addRegion")}
        </BookButton>
      </div>
    </>}
  </div>;
};
