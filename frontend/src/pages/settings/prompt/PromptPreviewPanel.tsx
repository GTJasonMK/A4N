import React, { useEffect, useRef, useState } from "react";
import { extractErrorMessage } from "../../../api";
import { promptPreviewRequest, promptRunTrial, promptTrialHistory } from "../../../api/prompt";
import type { PreviewPromptInput, PromptPreview, PromptTrialResult, PromptOutputDefinition } from "../../../api/generated/host";
import { BookButton } from "../../../components/ui/BookButton";
import { BookTextarea } from "../../../components/ui/BookInput";
import { LoadingSpinner } from "../../../components/ui/LoadingSpinner";
import { useI18n } from "../../../i18n";
import { isJsonRecord } from "../../../utils/jsonRecord";
import { parsePromptDefinitionDraft } from "./promptDefinitionDraft";

export const PromptPreviewPanel: React.FC<{ projectId: number | null; name: string; draft: string; outputs: PromptOutputDefinition[]; disabled: boolean }> = ({ projectId, name, draft, outputs, disabled }) => {
  const { t } = useI18n();
  const [variables, setVariables] = useState("{}");
  const [input, setInput] = useState("");
  const [outputName, setOutputName] = useState(outputs[0]?.name ?? "");
  const [result, setResult] = useState<{ signature: string; value: PromptPreview } | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [trialBusy, setTrialBusy] = useState(false);
  const [trial, setTrial] = useState<{ signature: string; value: PromptTrialResult } | null>(null);
  const [history, setHistory] = useState<PromptTrialResult[]>([]);
  const [comparison, setComparison] = useState<PromptTrialResult | null>(null);
  const trialRequest = useRef<{ signature: string; id: string } | null>(null);
  const active = useRef(true);
  const pending = useRef(false);
  useEffect(() => { active.current = true; return () => { active.current = false; }; }, []);
  const signature = JSON.stringify([name, draft, variables, input, projectId, outputName]);
  const current = result?.signature === signature ? result.value : null;
  const submitted = trialRequest.current?.signature === signature;
  const terminal = Boolean(submitted && trial && trial.value.trial_id === trialRequest.current?.id
    && ["completed", "failed", "outcome_unknown"].includes(trial.value.status));
  const nativeTools = outputs.find((output) => output.name === outputName)?.format === "tool_calls";
  const canTrial = parsePromptDefinitionDraft(draft).request_kind === "chat" && !nativeTools;
  const trialStatus = (status: string) => {
    switch (status) {
      case "preparing": return t("settingsPrompt.trialStatus_preparing");
      case "running": return t("settingsPrompt.trialStatus_running");
      case "completed": return t("settingsPrompt.trialStatus_completed");
      case "failed": return t("settingsPrompt.trialStatus_failed");
      case "outcome_unknown": return t("settingsPrompt.trialStatus_outcome_unknown");
      default: return status;
    }
  };

  const sampleInput = (): PreviewPromptInput => {
    const values: unknown = JSON.parse(variables);
    if (!isJsonRecord(values)) throw new Error(t("settingsPrompt.variablesObject"));
    return { name, definition: parsePromptDefinitionDraft(draft), variables: values, input, project_id: projectId, output_name: outputName || null };
  };

  const preview = async () => {
    if (pending.current) return;
    pending.current = true;
    setBusy(true);
    setError("");
    try {
      const value = await promptPreviewRequest(sampleInput());
      if (active.current) setResult({ signature, value });
    } catch (failure) {
      if (active.current) setError(extractErrorMessage(failure, t("settingsPrompt.previewFailed")));
    } finally {
      pending.current = false;
      if (active.current) setBusy(false);
    }
  };

  const runTrial = async () => {
    if (pending.current) return;
    pending.current = true;
    setTrialBusy(true);
    setError("");
    try {
      const preview = sampleInput();
      if (!submitted || terminal) trialRequest.current = { signature, id: crypto.randomUUID() };
      const value = await promptRunTrial({ trial_id: trialRequest.current!.id, preview });
      if (active.current) {
        setTrial({ signature, value });
        if (value.preview) setResult({ signature, value: value.preview });
      }
    } catch (failure) {
      if (active.current) setError(extractErrorMessage(failure, t("settingsPrompt.trialFailed")));
    } finally {
      pending.current = false;
      if (active.current) setTrialBusy(false);
    }
  };

  const loadHistory = async () => {
    if (pending.current) return;
    pending.current = true;
    setBusy(true);
    setError("");
    try { const values = await promptTrialHistory(name); if (active.current) setHistory(values); }
    catch (failure) { if (active.current) setError(extractErrorMessage(failure, t("settingsPrompt.historyFailed"))); }
    finally { pending.current = false; if (active.current) setBusy(false); }
  };

  return <div className="grid min-w-0 gap-4" data-prompt-preview>
    <div className="grid min-w-0 gap-3 sm:grid-cols-2">
      {outputs.length > 1 && <label className="grid gap-1 text-xs text-book-text-sub">
        {t("settingsPrompt.outputDefinition")}
        <select className="pyqt-input min-w-0 w-full" value={outputName} disabled={disabled}
          onChange={(event) => setOutputName(event.target.value)}>
          {outputs.map((output) => <option key={output.name} value={output.name}>{t(output.format === "tool_calls"
            ? "settingsPrompt.toolProtocol" : "settingsPrompt.jsonProtocol")}</option>)}
        </select>
      </label>}
    </div>
    {nativeTools && <p className="text-small text-book-text-muted">{t("settingsPrompt.nativeToolPreview")}</p>}
    <BookTextarea label={t("settingsPrompt.sampleVariables")} value={variables} spellCheck={false} disabled={disabled}
      onChange={(event) => setVariables(event.target.value)} rows={6} className="resize-y font-mono text-small" data-prompt-preview-variables />
    <BookTextarea label={t("settingsPrompt.sampleInput")} value={input} disabled={disabled}
      onChange={(event) => setInput(event.target.value)} rows={4} className="resize-y text-sm" data-prompt-preview-input />
    <div className="flex flex-wrap items-center gap-3">
      <BookButton variant="secondary" disabled={disabled || busy || trialBusy || nativeTools} onClick={() => void preview()} data-prompt-preview-run>
        {busy && <LoadingSpinner size="sm" />}{t("settingsPrompt.compilePreview")}
      </BookButton>
      {canTrial && <BookButton variant="secondary" disabled={disabled || busy || trialBusy} onClick={() => void runTrial()} data-prompt-trial-run>
        {trialBusy && <LoadingSpinner size="sm" />}{submitted && !terminal ? t("settingsPrompt.readTrialResult")
          : terminal ? t("settingsPrompt.runAnotherTrial") : t("settingsPrompt.runTrial")}
      </BookButton>}
      <span role="status" className="text-small text-book-text-muted">
        {busy ? t("settingsPrompt.previewLoading") : current ? t("settingsPrompt.estimatedInputTokens", { count: current.estimated_input_tokens })
          : result ? t("settingsPrompt.previewStale") : t("settingsPrompt.previewSampleHint")}
      </span>
    </div>
    {error && <p role="alert" className="break-words text-small text-error">{error}</p>}
    {(trial || comparison) && <div className={`grid min-w-0 gap-4 ${trial && comparison ? "xl:grid-cols-2" : ""}`}>
      {[trial?.value, comparison].filter((item): item is PromptTrialResult => Boolean(item)).map((item, index) => <section key={`${index}-${item.trial_id}`} className="grid min-w-0 gap-2" data-prompt-trial-id={item.trial_id}>
        <p role="status" className="text-small text-book-text-sub">{index === 0 && trial ? t("settingsPrompt.trialResult") : t("settingsPrompt.comparisonResult")}
          {item.status !== "completed" && ` · ${trialStatus(item.status)}`}
          {trial?.value === item && trial.signature !== signature && ` · ${t("settingsPrompt.trialInputChanged")}`}
        </p>
        <p className="text-caption text-book-text-muted">{t("settingsPrompt.trialReference", { id: item.trial_id.slice(0, 8) })}</p>
        {(item.error || item.validation_error) && <p role="alert" className="break-words text-small text-error">{item.error || item.validation_error}</p>}
        {item.response != null && <BookTextarea aria-label={index === 0 && trial ? t("settingsPrompt.trialResult") : t("settingsPrompt.comparisonResult")}
          value={item.response} readOnly rows={Math.min(12, Math.max(3, item.response.split("\n").length))} className="resize-y text-sm" data-prompt-trial-result />}
        <details className="min-w-0 text-small text-book-text-muted">
          <summary className="w-fit cursor-pointer">{t("settingsPrompt.trialRequestAndUsage")}</summary>
          <BookTextarea aria-label={t("settingsPrompt.trialRequestAndUsage")} value={JSON.stringify({ trial_id: item.trial_id, request: item.preview?.request, usage: item.usage }, null, 2)}
            readOnly rows={12} className="mt-2 resize-y font-mono text-small" />
        </details>
      </section>)}
    </div>}
    <details className="min-w-0 text-small text-book-text-muted">
      <summary className="w-fit cursor-pointer">{t("settingsPrompt.trialHistory")}</summary>
      <div className="mt-2 flex min-w-0 flex-wrap items-center gap-2">
        <BookButton size="sm" variant="ghost" disabled={disabled || busy || trialBusy} onClick={() => void loadHistory()}>{t("settingsPrompt.loadTrials")}</BookButton>
        {history.map((item, index) => <BookButton key={item.trial_id} size="sm" variant={comparison?.trial_id === item.trial_id ? "secondary" : "ghost"} disabled={item.trial_id === trial?.value.trial_id}
          onClick={() => setComparison(comparison?.trial_id === item.trial_id ? null : item)}>
          {t("settingsPrompt.recentTrial", { count: index + 1 })} · {item.trial_id.slice(0, 8)} · {trialStatus(item.status)}
        </BookButton>)}
      </div>
    </details>
    {current && <div className="grid min-w-0 gap-4">
      <BookTextarea label={t("settingsPrompt.compiledRequest")} value={JSON.stringify(current.request, null, 2)} readOnly
        rows={20} spellCheck={false} className="resize-y font-mono text-small" data-prompt-preview-result />
      <details className="min-w-0 text-small text-book-text-muted">
        <summary className="w-fit cursor-pointer">{t("settingsPrompt.resolvedRegions")}</summary>
        <BookTextarea aria-label={t("settingsPrompt.resolvedRegions")} value={JSON.stringify(current.definition, null, 2)} readOnly
          rows={16} spellCheck={false} className="mt-2 resize-y font-mono text-small" />
      </details>
    </div>}
  </div>;
};
