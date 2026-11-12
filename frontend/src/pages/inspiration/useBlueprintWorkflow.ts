import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { useNavigate } from "react-router-dom";
import { extractErrorMessage } from "../../api";
import { isPositiveSafeInteger } from "../../utils/numberRange";
import {
  type Blueprint, generateBlueprint, getBlueprint, matchesBlueprintTaskResult,
  previewGenerateBlueprintRequest, previewRefineBlueprintRequest, refineBlueprint, syncBlueprintMaterials,
} from "../../api/blueprint";
import { generationClient } from "../../api/generationTasks";
import type { GenerationTaskHandle } from "../../api/generated/generationContracts";
import type { ModelRequestPreview } from "../../api/requestPreview";
import { canEditProjectMaterials, type NovelProject } from "../../api/project";
import { useProgressTask } from "../../hooks/useProgressTask";
import { runGenerationProgressTaskThen } from "../../hooks/runGenerationProgressTask";
import { getGenerationTaskViewState, useGenerationTasksStore, generationTaskKey } from "../../store/generationTasks";
import type { ToastType } from "../../components/feedback/Toast";
import { generationTaskRecoveryIssue, resolveFormalResultRecovery, type GenerationTaskViewState } from "../../utils/generationEventReducer";
import { isCancelledOperation } from "../../utils/cancellation";
import { getProjectPrimaryRoute } from "../../utils/projectRouting";
import { buildInspirationTranscript, type Stage } from "./inspirationChatUtils";
import type { Message } from "./shared";
import { useI18n } from "../../i18n";

type AddToast = (message: string, type: ToastType) => void;
type BlueprintOperation = "generation" | "refinement";
const FREE_BLUEPRINT_GENRE = "自由创作";
const FREE_BLUEPRINT_INSTRUCTION = "用户尚未提供具体灵感，请自由随机生成一个完整、自洽、可写作的小说蓝图，并自行决定题材、人物、世界观与核心冲突。";

interface UseBlueprintWorkflowOptions {
  projectId: number;
  project: NovelProject | null;
  messages: Message[];
  sending: boolean;
  latestConversationState: Record<string, unknown> | undefined;
  progressSummary: string | undefined;
  nextQuestion: string | undefined;
  projectReadAvailable: boolean;
  addToast: AddToast;
}

export const buildBlueprintGenerationInput = ({
  project, messages, latestConversationState, progressSummary, nextQuestion,
}: Pick<UseBlueprintWorkflowOptions, "messages" | "latestConversationState" | "progressSummary" | "nextQuestion"> & {
  project: Pick<NovelProject, "id" | "title" | "status" | "project_type" | "description">;
}) => {
  const conversationState = latestConversationState ?? {};
  const genre = typeof conversationState.genre === "string" ? conversationState.genre.trim() : "";
  const inspirationTranscript = messages.some((message) => message.role === "user")
    ? buildInspirationTranscript(messages) : "";
  return {
    project_id: project.id, title: project.title, genre: genre || FREE_BLUEPRINT_GENRE,
    variables: {
      inspiration_transcript: inspirationTranscript,
      ...(inspirationTranscript ? {} : { generation_instruction: FREE_BLUEPRINT_INSTRUCTION }),
      conversation_state: conversationState, progress_summary: progressSummary ?? null, next_question: nextQuestion ?? null,
      project: { id: project.id, title: project.title, status: project.status, project_type: project.project_type, description: project.description },
    },
  };
};

export const useBlueprintWorkflow = ({
  projectId, project, messages, sending, latestConversationState, progressSummary, nextQuestion, projectReadAvailable, addToast,
}: UseBlueprintWorkflowOptions) => {
  const { t } = useI18n();
  const navigate = useNavigate();
  const { runProgressTask } = useProgressTask();
  const [stage, setStage] = useState<Stage>("conversation");
  const [blueprint, setBlueprint] = useState<Blueprint | null>(null);
  const [blueprintConsistencyWarning, setBlueprintConsistencyWarning] = useState<string | null>(null);
  const [active, setActive] = useState<{ handle: GenerationTaskHandle; operation: BlueprintOperation } | null>(null);
  const [generating, setGenerating] = useState(false);
  const [refining, setRefining] = useState(false);
  const [requestPreviewOpen, setRequestPreviewOpen] = useState(false);
  const [requestPreviewLoading, setRequestPreviewLoading] = useState(false);
  const [requestPreviewData, setRequestPreviewData] = useState<ModelRequestPreview | null>(null);
  const activeProjectIdRef = useRef(projectId);
  const mountedRef = useRef(true);
  const busyRef = useRef(false);
  const followingRef = useRef<string | null>(null);
  const requestPreviewSeqRef = useRef(0);
  const requestVersionRef = useRef(0);
  const confirmTimeoutRef = useRef<number | null>(null);
  activeProjectIdRef.current = projectId;
  const isCurrentProject = useCallback((id: number) => mountedRef.current && activeProjectIdRef.current === id, []);

  useLayoutEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      requestVersionRef.current += 1;
      requestPreviewSeqRef.current += 1;
      if (confirmTimeoutRef.current != null) window.clearTimeout(confirmTimeoutRef.current);
    };
  }, []);
  useLayoutEffect(() => {
    setStage("conversation");
    setBlueprint(null);
    setBlueprintConsistencyWarning(null);
    setGenerating(false);
    setRefining(false);
    setActive(null);
    setRequestPreviewOpen(false);
    setRequestPreviewLoading(false);
    setRequestPreviewData(null);
    busyRef.current = false;
    followingRef.current = null;
    requestVersionRef.current += 1;
    requestPreviewSeqRef.current += 1;
  }, [projectId]);

  useEffect(() => {
    if (!project || project.id !== projectId || !isPositiveSafeInteger(projectId)) return;
    let mounted = true;
    void generationClient.listActive(projectId).then((items) => {
      if (!mounted || !isCurrentProject(projectId) || busyRef.current) return;
      const item = items.find((candidate) => candidate.started.project_id === projectId
        && ["blueprint_generation", "blueprint_refinement"].includes(candidate.started.target?.kind ?? ""));
      if (!item) return;
      const operation = item.started.target?.kind === "blueprint_refinement" ? "refinement" : "generation";
      busyRef.current = true;
      setGenerating(operation === "generation");
      setRefining(operation === "refinement");
      setActive({ handle: item.handle, operation });
    }).catch((error) => {
      if (mounted && isCurrentProject(projectId)) addToast(extractErrorMessage(error, t("inspiration.restoreBlueprintFailed")), "error");
    });
    return () => { mounted = false; };
  }, [addToast, isCurrentProject, project, projectId, t]);

  useEffect(() => {
    if (!active) return;
    const { handle, operation } = active;
    const key = generationTaskKey(handle.task_id, handle.attempt);
    if (followingRef.current === key) return;
    followingRef.current = key;
    const isCurrent = () => isCurrentProject(projectId) && followingRef.current === key;
    let resultReadStarted = false;
    const readResult = async (task: GenerationTaskViewState) => {
      resultReadStarted = true;
      const recoveryIssue = generationTaskRecoveryIssue(task);
      let persisted: Blueprint | null;
      try {
        persisted = await getBlueprint(projectId);
      } catch (error) {
        const recovery = resolveFormalResultRecovery({ t, recoveryIssue, consistent: false,
          hasPersisted: false, hasResultRef: Boolean(task.resultRef), domain: "blueprint" });
        if (recovery.shouldMarkConsistencyError) useGenerationTasksStore.getState().dispatch(key, { type: "client_state", state: "consistency_error" });
        throw new Error(`${recovery.message}：${extractErrorMessage(error, t("inspiration.blueprintFailed"))}`);
      }
      if (!isCurrent()) return;
      const recovery = resolveFormalResultRecovery({ t, recoveryIssue,
        consistent: matchesBlueprintTaskResult(persisted, projectId, task.resultRef),
        hasPersisted: Boolean(persisted), hasResultRef: Boolean(task.resultRef), domain: "blueprint" });
      if (recovery.kind !== "ok") {
        if (recovery.shouldMarkConsistencyError) useGenerationTasksStore.getState().dispatch(key, { type: "client_state", state: "consistency_error" });
        if (recovery.kind === "readonly" && persisted) {
          setBlueprint(persisted);
          setStage("confirm");
          setBlueprintConsistencyWarning(recovery.warning);
        }
        throw new Error(recovery.message);
      }
      if (!persisted) throw new Error(t("inspiration.blueprintFailed"));
      const warnings = await syncBlueprintMaterials(projectId);
      if (!isCurrent()) return;
      setBlueprintConsistencyWarning(null);
      setBlueprint(persisted);
      if (operation === "generation") setStage("confirm");
      if (warnings.length > 0) addToast(warnings.join(t("common.summarySeparator")), "info");
    };
    void runGenerationProgressTaskThen(runProgressTask, handle, {
      title: t(operation === "refinement" ? "inspiration.adjustBlueprint" : "inspiration.blueprintTitle"),
      startMessage: t(operation === "refinement" ? "inspiration.refining" : "inspiration.startBlueprint"),
      successMessage: t(operation === "refinement" ? "inspiration.blueprintOptimized" : "inspiration.blueprintGenerated"),
      errorMessage: t("inspiration.blueprintFailed"),
    }, readResult).catch(async (error) => {
      if (!isCurrent()) return;
      const task = getGenerationTaskViewState(handle.task_id, handle.attempt);
      if (!resultReadStarted && task && generationTaskRecoveryIssue(task) && task.resultRef) {
        try { await readResult(task); } catch (failure) { error = failure; }
      }
      if (!isCurrent()) return;
      const message = extractErrorMessage(error, t("inspiration.blueprintFailed"));
      if (!isCancelledOperation(message)) addToast(message, "error");
    }).finally(() => {
      if (!isCurrent()) return;
      busyRef.current = false;
      setGenerating(false);
      setRefining(false);
      setActive(null);
    });
  }, [active, addToast, isCurrentProject, projectId, runProgressTask, t]);

  const canGenerate = stage === "conversation" && project != null && projectReadAvailable
    && canEditProjectMaterials(project) && !sending && !generating && !refining;
  const handleBackToConversation = useCallback(() => { setBlueprintConsistencyWarning(null); setStage("conversation"); }, []);
  const buildInput = useCallback((current: NovelProject) => buildBlueprintGenerationInput({
    project: current, messages, latestConversationState, progressSummary, nextQuestion,
  }), [messages, latestConversationState, progressSummary, nextQuestion]);
  const handleGenerateBlueprint = useCallback(async () => {
    if (!project || !canGenerate || busyRef.current) return;
    busyRef.current = true;
    const requestVersion = requestVersionRef.current;
    setGenerating(true);
    setBlueprintConsistencyWarning(null);
    try {
      const handle = await generateBlueprint(buildInput(project));
      if (isCurrentProject(projectId) && requestVersionRef.current === requestVersion) setActive({ handle, operation: "generation" });
    } catch (error) {
      if (!isCurrentProject(projectId) || requestVersionRef.current !== requestVersion) return;
      busyRef.current = false;
      setGenerating(false);
      addToast(extractErrorMessage(error, t("inspiration.startBlueprintFailed")), "error");
    }
  }, [project, canGenerate, buildInput, isCurrentProject, projectId, addToast, t]);

  const closeRequestPreview = useCallback(() => {
    requestPreviewSeqRef.current += 1;
    setRequestPreviewOpen(false);
    setRequestPreviewLoading(false);
    setRequestPreviewData(null);
  }, []);
  const preview = useCallback(async (request: () => Promise<ModelRequestPreview>) => {
    const sequence = ++requestPreviewSeqRef.current;
    setRequestPreviewOpen(true);
    setRequestPreviewLoading(true);
    setRequestPreviewData(null);
    try {
      const result = await request();
      if (isCurrentProject(projectId) && requestPreviewSeqRef.current === sequence) setRequestPreviewData(result);
    } catch (error) {
      if (isCurrentProject(projectId) && requestPreviewSeqRef.current === sequence) {
        addToast(extractErrorMessage(error, t("inspiration.previewBlueprintFailed")), "error");
        setRequestPreviewOpen(false);
      }
    } finally {
      if (isCurrentProject(projectId) && requestPreviewSeqRef.current === sequence) setRequestPreviewLoading(false);
    }
  }, [addToast, isCurrentProject, projectId, t]);
  const handlePreviewGenerateBlueprint = useCallback(async () => {
    if (project && canGenerate) await preview(() => previewGenerateBlueprintRequest(buildInput(project)));
  }, [project, canGenerate, preview, buildInput]);
  const requireRefinement = useCallback((focus: string) => {
    if (!project || busyRef.current) return false;
    if (!projectReadAvailable) { addToast(t("common.operationInProgress"), "error"); return false; }
    if (!canEditProjectMaterials(project)) { addToast(t("errors.noEditPermission"), "error"); return false; }
    if (!focus.trim()) { addToast(t("inspiration.missingRefineFocus"), "error"); return false; }
    return true;
  }, [project, projectReadAvailable, addToast, t]);
  const handleRefineBlueprint = useCallback(async (focus: string) => {
    if (!requireRefinement(focus)) return false;
    busyRef.current = true;
    const requestVersion = requestVersionRef.current;
    setRefining(true);
    setBlueprintConsistencyWarning(null);
    try {
      const handle = await refineBlueprint({ project_id: projectId, focus: focus.trim(), variables: null });
      if (!isCurrentProject(projectId) || requestVersionRef.current !== requestVersion) return false;
      setActive({ handle, operation: "refinement" });
      return true;
    } catch (error) {
      if (!isCurrentProject(projectId) || requestVersionRef.current !== requestVersion) return false;
      busyRef.current = false;
      setRefining(false);
      addToast(extractErrorMessage(error, t("inspiration.startRefineFailed")), "error");
      return false;
    }
  }, [requireRefinement, projectId, isCurrentProject, addToast, t]);
  const handlePreviewRefineBlueprint = useCallback(async (focus: string) => {
    if (requireRefinement(focus)) await preview(() => previewRefineBlueprintRequest({ project_id: projectId, focus: focus.trim(), variables: null }));
  }, [requireRefinement, preview, projectId]);
  const handleConfirmBlueprint = useCallback(() => {
    if (!project) return;
    if (!projectReadAvailable) { addToast(t("common.operationInProgress"), "error"); return; }
    setStage("display");
    if (confirmTimeoutRef.current != null) window.clearTimeout(confirmTimeoutRef.current);
    confirmTimeoutRef.current = window.setTimeout(() => {
      confirmTimeoutRef.current = null;
      if (isCurrentProject(projectId)) navigate(getProjectPrimaryRoute(project), { replace: true });
    }, 1200);
  }, [project, projectReadAvailable, addToast, t, isCurrentProject, projectId, navigate]);

  return { stage, blueprint, blueprintConsistencyWarning, generating, refining,
    requestPreviewOpen, requestPreviewLoading, requestPreviewData, closeRequestPreview, canGenerate,
    handleBackToConversation, handleGenerateBlueprint, handlePreviewGenerateBlueprint,
    handleRefineBlueprint, handlePreviewRefineBlueprint, handleConfirmBlueprint };
};
