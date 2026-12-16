import { useEffect, useState } from "react";
import { listAllProjects } from "../../../api/project";
import { extractErrorMessage } from "../../../api";
import { ThemedSelect } from "../../../components/ui/ThemedSelect";
import { BookButton } from "../../../components/ui/BookButton";
import { useI18n } from "../../../i18n";

export function PromptProjectSelect({ value, disabled, onChange }: {
  value: number | null; disabled: boolean; onChange: (value: number | null) => void;
}) {
  const { t } = useI18n();
  const [projects, setProjects] = useState<{ id: number; title: string }[]>([]);
  const [error, setError] = useState<unknown>(null);
  const [attempt, setAttempt] = useState(0);
  const [loading, setLoading] = useState(true);
  useEffect(() => {
    let active = true;
    setLoading(true);
    setError(null);
    listAllProjects({ access_scope: "all" }).then(
      (items) => { if (active) setProjects(items); },
      (failure) => { if (active) setError(failure); },
    ).finally(() => { if (active) setLoading(false); });
    return () => { active = false; };
  }, [attempt]);
  return <div className="grid min-w-0 gap-1">
    <ThemedSelect aria-label={t("settingsPrompt.configurationScope")} value={value ?? ""}
      disabled={disabled || loading || error != null} onChange={(next) => onChange(next ? Number(next) : null)}>
      <option value="">{t("settingsPrompt.globalScope")}</option>
      {projects.map((project) => <option key={project.id} value={project.id}>{project.title}</option>)}
    </ThemedSelect>
    {error != null && <div role="alert" className="flex flex-wrap items-center gap-2 text-small text-error">
      <span>{extractErrorMessage(error, t("settingsPrompt.loadFailed"))}</span>
      <BookButton variant="ghost" size="sm" onClick={() => setAttempt((value) => value + 1)}>{t("common.retry")}</BookButton>
    </div>}
  </div>;
}
