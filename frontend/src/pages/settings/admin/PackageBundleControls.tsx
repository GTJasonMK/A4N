import { useEffect, useRef, useState } from "react";
import { extractErrorMessage } from "../../../api";
import {
  cancelPackageDownload, getPackageDownloadProgress, installRegistryPackage,
  removePackageBundle, rollbackPackageBundle,
} from "../../../api/package";
import type {
  AvailablePackageSummary, InstallRegistryPackageInput, PackageDownloadProgressSummary,
  PackageOverview,
} from "../../../api/generated/page";
import { confirmDialog } from "../../../components/feedback/ConfirmDialog";
import { BookButton } from "../../../components/ui/BookButton";
import { useI18n } from "../../../i18n";

export function PackageBundleControls({ item, available, disabled, onChanged, onBusyChange }: {
  item: PackageOverview;
  available?: AvailablePackageSummary;
  disabled: boolean;
  onChanged: () => void;
  onBusyChange: (busy: boolean) => void;
}) {
  const { t } = useI18n();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [progress, setProgress] = useState<PackageDownloadProgressSummary | null>(null);
  const [pending, setPending] = useState<InstallRegistryPackageInput | null>(null);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);

  useEffect(() => {
    if (!busy || !pending) return;
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    const poll = async () => {
      try {
        const next = await getPackageDownloadProgress({ operation_id: pending.operation_id });
        if (!active) return;
        setProgress(next);
        timer = setTimeout(() => { void poll(); }, 1_000);
      } catch (cause) {
        if (active) setError(extractErrorMessage(cause, t("settingsAdmin.packageProgressFailed")));
      }
    };
    void poll();
    return () => { active = false; clearTimeout(timer); };
  }, [busy, pending, t]);

  const perform = async (action: () => Promise<unknown>) => {
    setBusy(true);
    onBusyChange(true);
    setError(null);
    try {
      await action();
      if (mounted.current) {
        setPending(null);
        setProgress(null);
        onChanged();
      }
    } catch (cause) {
      if (mounted.current) setError(extractErrorMessage(cause, t("settingsAdmin.packageActionFailed")));
    } finally {
      if (mounted.current) {
        setBusy(false);
        onBusyChange(false);
      }
    }
  };

  const install = () => {
    if (!available || busy || disabled) return;
    const request: InstallRegistryPackageInput = pending?.version === available.version
      ? { ...pending, resume: true }
      : { package_id: item.package_id, version: available.version, operation_id: crypto.randomUUID(), resume: false };
    setPending(request);
    void perform(() => installRegistryPackage(request));
  };

  const remove = async () => {
    if (busy || disabled || !await confirmDialog({
      message: t("settingsAdmin.removePackageConfirm", { package: item.package_id }),
      confirmText: t("settingsAdmin.removePackage"), dialogType: "warning",
    })) return;
    void perform(() => removePackageBundle({ package_id: item.package_id, operation_id: crypto.randomUUID() }));
  };

  const cancel = async () => {
    if (!pending) return;
    try {
      setProgress(await cancelPackageDownload({ operation_id: pending.operation_id }));
    } catch (cause) {
      setError(extractErrorMessage(cause, t("settingsAdmin.packageActionFailed")));
    }
  };

  if (item.required) return null;
  const installed = item.installation === "installed";
  const canMutate = !busy && !disabled && (!installed || item.host_state === "disabled");
  const canInstall = available && (!installed || available.version !== item.installed_version);
  const ratio = progress?.total_bytes
    ? Math.min(100, Math.round(progress.downloaded_bytes * 100 / progress.total_bytes))
    : undefined;

  return (
    <div className="mt-3 flex min-w-0 flex-col gap-2" data-package-bundle-controls>
      <div className="flex flex-wrap gap-2">
        {canInstall ? (
          <BookButton size="sm" onClick={install} disabled={!canMutate} data-package-install>
            {pending ? t("settingsAdmin.resumePackageDownload") : installed
              ? t("settingsAdmin.updatePackage") : t("settingsAdmin.installPackage")}
            {` ${available.version}`}
          </BookButton>
        ) : null}
        {installed ? (
          <>
            <BookButton size="sm" variant="ghost" disabled={!canMutate} onClick={() => {
              void perform(() => rollbackPackageBundle({ package_id: item.package_id, operation_id: crypto.randomUUID() }));
            }}>{t("settingsAdmin.rollbackPackage")}</BookButton>
            <BookButton size="sm" variant="ghost" disabled={!canMutate} onClick={() => { void remove(); }}>
              {t("settingsAdmin.removePackage")}
            </BookButton>
          </>
        ) : null}
        {busy && pending ? (
          <BookButton size="sm" variant="ghost" onClick={() => { void cancel(); }}
            disabled={progress?.state === "cancelled" || progress?.state === "ready"}>
            {t("settingsAdmin.cancelPackageDownload")}
          </BookButton>
        ) : null}
      </div>
      {busy && progress ? (
        <div className="min-w-0 text-small text-book-text-muted" role="status">
          <progress className="h-2 w-full accent-book-primary" max={100} value={ratio}
            aria-label={t("settingsAdmin.packageDownloadProgress")} />
          {ratio == null ? `${Math.round(progress.downloaded_bytes / 1024)} KiB` : `${ratio}%`}
        </div>
      ) : null}
      {error ? <p className="break-words text-small text-error" role="alert">{error}</p> : null}
    </div>
  );
}
