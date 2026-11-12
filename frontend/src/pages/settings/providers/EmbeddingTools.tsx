import { useEffect, useState } from "react";
import type { ConfigScope, EmbeddingConfigSummary } from "../../../api/generated/config";
import { listLocalEmbeddingModels, getEmbeddingModelDownloadInfo, downloadEmbeddingModel, cancelEmbeddingModelDownload, deleteLocalEmbeddingModel, type LocalEmbeddingModel, type EmbeddingModelDownloadInfo } from "../../../api/config";
import { readEmbeddingDevicePath, saveEmbeddingDevicePath } from "../../../api/embeddingDeviceSettings";
import { canUseLocalDesktopEmbedding } from "../../../utils/runtimeMode";
import { FastembedModelPanel } from "../embedding/FastembedModelPanel";
import { BookInput } from "../../../components/ui/BookInput";
import { BookButton } from "../../../components/ui/BookButton";
import { FormField } from "../config-list/FormField";
import { confirmDialog } from "../../../components/feedback/ConfirmDialog";
import { useToast } from "../../../components/feedback/Toast";
import { useDirty } from "../../../components/navigation/dirtyRegistry";
import { extractErrorMessage } from "../../../api";
import { useI18n } from "../../../i18n";

export function EmbeddingTools({ model, scope }: { model: EmbeddingConfigSummary; scope: ConfigScope }) {
  const { t } = useI18n();
  const device = scope === "personal" && canUseLocalDesktopEmbedding();
  const initialPath = device ? readEmbeddingDevicePath(model.id) ?? "" : "";
  const [path, setPath] = useState(initialPath);
  const [savedPath, setSavedPath] = useState(initialPath);
  const [localModel, setLocalModel] = useState<LocalEmbeddingModel | null>(null);
  const [downloadInfo, setDownloadInfo] = useState<EmbeddingModelDownloadInfo | null>(null);
  const [taskId, setTaskId] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [revision, setRevision] = useState(0);
  const [error, setError] = useState<string | null>(null);
  useDirty(`embedding-device:${scope}:${model.id}`, path !== savedPath || busy, () => setPath(savedPath), () => !busy);
  useEffect(() => {
    let active = true;
    void Promise.all([listLocalEmbeddingModels(scope), getEmbeddingModelDownloadInfo(model.model, scope)]).then(([models, info]) => {
      if (!active) return;
      setLocalModel(models.find((item) => item.model_code === model.model || item.name === model.model) ?? null);
      setDownloadInfo(info);
    }).catch((reason) => { if (active) setError(extractErrorMessage(reason, t("modelAccess.loadFailed"))); });
    return () => { active = false; };
  }, [model.model, scope, revision, t]);
  const run = async (operation: () => Promise<unknown>) => {
    setBusy(true); setError(null);
    try { await operation(); setRevision((revision) => revision + 1); }
    catch (reason) { setError(extractErrorMessage(reason, t("modelAccess.saveFailed"))); }
    finally { setBusy(false); setTaskId(null); }
  };
  return <details className="mt-3 border-t border-book-border/30 pt-2"><summary className="cursor-pointer text-xs text-book-text-sub">{t(device ? "modelAccess.device" : "modelAccess.server")} · FastEmbed</summary><div className="mt-3 space-y-3">
    {error && <p role="alert" className="break-words text-xs text-danger">{error}</p>}
    <FastembedModelPanel model={localModel} downloadInfo={downloadInfo} modelName={model.model} busy={busy} modelHostLabel={t(device ? "modelAccess.device" : "modelAccess.server")} onDownload={() => {
      const id = crypto.randomUUID(); setTaskId(id); void run(() => downloadEmbeddingModel(model.model, id, scope));
    }} onDelete={async () => {
      if (await confirmDialog({ title: t("common.delete"), message: t("modelAccess.removeMessage", { name: model.model }), dialogType: "warning" })) await run(() => deleteLocalEmbeddingModel(model.model, scope));
    }} />
    {busy && taskId && <BookButton size="sm" variant="secondary" disabled={cancelling} onClick={async () => {
      setCancelling(true);
      try { await cancelEmbeddingModelDownload(taskId, scope); }
      catch (reason) { setError(extractErrorMessage(reason, t("modelAccess.saveFailed"))); }
      finally { setCancelling(false); }
    }}>{t("common.cancel")}</BookButton>}
    {device && <div className="flex flex-wrap items-end gap-2"><div className="min-w-0 flex-1"><FormField label={t("modelAccess.devicePath")}><BookInput value={path} disabled={busy} onChange={(event) => setPath(event.target.value)} /></FormField></div><BookButton size="sm" variant="secondary" disabled={busy || path === savedPath} onClick={() => { void run(async () => { await saveEmbeddingDevicePath(model.id, path); setSavedPath(path.trim()); setPath(path.trim()); useToast.getState().addToast(t("modelAccess.pathSaved"), "success"); }); }}>{t("modelAccess.saveDevicePath")}</BookButton></div>}
  </div></details>;
}
