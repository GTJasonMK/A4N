import React, { useEffect, useRef, useState } from "react";
import { extractErrorMessage } from "../../../api";
import { promptVersionDiff, promptVersionHistory } from "../../../api/prompt";
import type { PromptVersionSummary } from "../../../api/generated/host";
import { BookButton } from "../../../components/ui/BookButton";
import { BookTextarea } from "../../../components/ui/BookInput";
import { useI18n } from "../../../i18n";

export const PromptHistoryPanel: React.FC<{ name: string; version: string }> = ({ name, version }) => {
  const { t } = useI18n();
  const [versions, setVersions] = useState<PromptVersionSummary[]>([]);
  const [selected, setSelected] = useState("");
  const [diff, setDiff] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const seq = useRef(0);
  useEffect(() => () => { seq.current += 1; }, []);
  const compare = async (previous?: string) => {
    const request = ++seq.current;
    setBusy(true);
    setError("");
    try {
      const history = await promptVersionHistory(name);
      const prior = previous || history.find((item) => item.version !== version)?.version;
      const next = prior ? await promptVersionDiff(name, prior, version) : "";
      if (request !== seq.current) return;
      setVersions(history);
      setSelected(prior || "");
      setDiff(next);
    } catch (failure) {
      if (request === seq.current) setError(extractErrorMessage(failure, t("settingsPrompt.historyFailed")));
    } finally { if (request === seq.current) setBusy(false); }
  };
  return <details className="min-w-0 border-t border-book-border/40 pt-3 text-small text-book-text-muted">
    <summary className="w-fit cursor-pointer">{t("settingsPrompt.versionComparison")} ({version})</summary>
    <div className="mt-3 grid min-w-0 gap-3">
      <div className="flex min-w-0 flex-wrap items-center gap-2">
        {versions.length > 1 && <select aria-label={t("settingsPrompt.previousVersion")} className="pyqt-input min-w-0 max-w-full"
          value={selected} disabled={busy} onChange={(event) => { setSelected(event.target.value); void compare(event.target.value); }}>
          {versions.filter((item) => item.version !== version).map((item) => <option key={item.version} value={item.version}>
            {item.version} · {new Date(item.timestamp).toLocaleString()}
          </option>)}
        </select>}
        <BookButton variant="ghost" size="sm" disabled={busy} onClick={() => void compare()}>{t("settingsPrompt.loadComparison")}</BookButton>
      </div>
      {error && <p role="alert" className="break-words text-error">{error}</p>}
      {versions.length > 0 && !diff && <p role="status">{t("settingsPrompt.noVersionDifference")}</p>}
      {diff && <BookTextarea label={t("settingsPrompt.savedVersionDiff")} readOnly value={diff} rows={14}
        className="resize-y font-mono text-small" />}
    </div>
  </details>;
};
