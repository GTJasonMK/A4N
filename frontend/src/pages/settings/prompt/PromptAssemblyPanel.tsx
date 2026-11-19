import React, { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Code2, Plus, RefreshCw, RotateCcw, Save, Trash2 } from "lucide-react";
import { extractErrorMessage } from "../../../api";
import {
  promptAssemblyGet,
  promptAssemblyList,
  promptAssemblyReset,
  promptAssemblySave,
} from "../../../api/prompt";
import type {
  PromptAssemblyBlock,
  PromptAssemblyOutput,
  PromptAssemblySummary,
  PromptAssemblyConfig,
  PromptOutputDefinition,
  PromptAssemblyTemplateSource,
} from "../../../api/generated/host";
import { useToast } from "../../../components/feedback/Toast";
import { confirmDialog } from "../../../components/feedback/ConfirmDialog";
import { BookButton } from "../../../components/ui/BookButton";
import { LoadingSpinner } from "../../../components/ui/LoadingSpinner";
import { ThemedSelect } from "../../../components/ui/ThemedSelect";
import { PromptProjectSelect } from "./PromptProjectSelect";
import { useI18n } from "../../../i18n";
import { useDirty } from "../../../components/navigation/dirtyRegistry";
import { loadOutputDraft, parseOutputDraft, newOutputField, sampleForSchema, type OutputEditorDraft, type OutputFieldDraft, type OutputFieldType } from "./structuredOutput";
import { canonicalJson } from "../../../utils/contentHash";
import { asJsonRecord } from "../../../utils/jsonRecord";
import { splitTemplateSections } from "./promptSections";
import { RequiredOutputFields } from "./RequiredOutputFields";
import { PromptSectionEditor } from "./PromptSectionEditor";

export const PROMPT_ASSEMBLY_DIRTY_KEY = "settings-prompt-assembly";

interface PromptAssemblyPanelProps {
  promptName: string;
  promptDescription: string;
  promptListReady: boolean;
  promptListRevision: number;
}

type PromptAssemblyDraft = {
  blocks: PromptAssemblyBlock[];
  output: OutputEditorDraft;
};

const emptyConfig: PromptAssemblyDraft = {
  blocks: [],
  output: { mode: "builder", fields: [], definitions: [], customized: false },
};

const parseConfig = (draft: PromptAssemblyDraft): PromptAssemblyConfig => ({
  blocks: draft.blocks.map((block) => ({ ...block })),
  output_contract: parseOutputDraft(draft.output),
});
const MAX_PROMPT_ASSEMBLY_BLOCKS = 64;
const emptyPreview = { text: "", error: null as string | null };

const projectContextField = (key: string): string =>
  key.startsWith("project_info.") ? key.slice("project_info.".length) : key;

const displayContextValue = (value: unknown, emptyLabel: string): string => {
  if (value == null || value === "") return emptyLabel;
  if (typeof value === "string") return value;
  return JSON.stringify(value, null, 2);
};

const cloneConfig = (output: PromptAssemblyOutput): PromptAssemblyDraft => {
  return {
    blocks: output.config.blocks.map((block) => ({ ...block })),
    output: loadOutputDraft(output.config.output_contract, output.output_definitions),
  };
};

const callOptionLabel = (
  callKey: string,
  t: (key: "settingsPrompt.assemblyGenericCall" | "settingsPrompt.assemblyFeatureCall" | "settingsPrompt.assemblyPreviewCall") => string,
): string => {
  if (callKey.startsWith("prompt:")) return t("settingsPrompt.assemblyGenericCall");
  return t(callKey.includes("preview") ? "settingsPrompt.assemblyPreviewCall" : "settingsPrompt.assemblyFeatureCall");
};

export const PromptAssemblyPanel: React.FC<PromptAssemblyPanelProps> = ({
  promptName,
  promptDescription,
  promptListReady,
  promptListRevision,
}) => {
  const { addToast } = useToast();
  const { t } = useI18n();
  const editorId = React.useId();
  const [editorTab, setEditorTab] = useState<"instructions" | "context" | "output" | "preview">("instructions");
  const [outputDefinitions, setOutputDefinitions] = useState<PromptOutputDefinition[]>([]);
  const [templateSources, setTemplateSources] = useState<PromptAssemblyTemplateSource[]>([]);
  const projectContextLabels: Record<string, string> = {
    id: t("settingsPrompt.projectContextId"),
    title: t("settingsPrompt.projectContextTitle"),
    description: t("settingsPrompt.projectContextDescription"),
    project_type: t("settingsPrompt.projectContextType"),
    project_kind: t("settingsPrompt.projectContextKind"),
    source_sync_status: t("settingsPrompt.projectContextSyncStatus"),
    status: t("settingsPrompt.projectContextStatus"),
    current_chapter: t("settingsPrompt.projectContextCurrentChapter"),
    raw_blueprint: t("settingsPrompt.projectContextRawBlueprint"),
    import_analysis_progress: t("settingsPrompt.projectContextImportProgress"),
    export_config: t("settingsPrompt.projectContextExportConfig"),
    structured_outputs: t("settingsPrompt.structuredOutputs"),
  };
  const [summaries, setSummaries] = useState<PromptAssemblySummary[]>([]);
  const [callKey, setCallKey] = useState("");
  const [projectId, setProjectId] = useState<number | null>(null);
  const [savedConfig, setSavedConfig] = useState(emptyConfig);
  const [draft, setDraft] = useState(emptyConfig);
  const [source, setSource] = useState<PromptAssemblyOutput["source"]>("system_default");
  const [projectContext, setProjectContext] = useState<Record<string, unknown>>({});
  const [savedPreview, setSavedPreview] = useState(emptyPreview);
  const [preview, setPreview] = useState("");
  const [previewError, setPreviewError] = useState<string | null>(null);
  const [previewing, setPreviewing] = useState(false);
  const [sample, setSample] = useState("");
  const [sampleResult, setSampleResult] = useState("");
  const [sampleError, setSampleError] = useState<string | null>(null);
  const [sampleAction, setSampleAction] = useState<"generate" | "check" | null>(null);
  const checkingSample = sampleAction !== null;
  const [loadingList, setLoadingList] = useState(true);
  const [loadingConfig, setLoadingConfig] = useState(false);
  const [saving, setSaving] = useState(false);
  const [resetting, setResetting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [errorKind, setErrorKind] = useState<"list" | "config" | null>(null);
  const [errorOwnerKey, setErrorOwnerKey] = useState<string | null>(null);
  const [loadedScopeKey, setLoadedScopeKey] = useState<string | null>(null);
  const scopeSeqRef = useRef(0);
  const previewSeqRef = useRef(0);
  const sampleSeqRef = useRef(0);
  const summarySeqRef = useRef(0);
  const loadedScopeKeyRef = useRef<string | null>(null);
  const activeScopeKeyRef = useRef<string | null>(null);
  const activePromptListRevisionRef = useRef(promptListRevision);

  const calls = useMemo(
    () => summaries.filter((summary) => summary.prompt_name === promptName),
    [promptName, summaries],
  );
  const selected = calls.find((summary) => summary.call_key === callKey) ?? calls[0];
  const contextVariables = selected?.project_context_variables ?? [];
  const configScopeKey = selected
    ? JSON.stringify([selected.prompt_name, selected.call_key, projectId])
    : null;
  useLayoutEffect(() => {
    activeScopeKeyRef.current = configScopeKey;
  }, [configScopeKey]);
  useLayoutEffect(() => {
    activePromptListRevisionRef.current = promptListRevision;
  }, [promptListRevision]);
  const configReady = configScopeKey != null && loadedScopeKey === configScopeKey;
  const { config, contractError } = useMemo(() => {
    try { return { config: parseConfig(draft), contractError: "" }; }
    catch (error) { return { config: null, contractError: extractErrorMessage(error, t("settingsPrompt.outputContractInvalid")) }; }
  }, [draft, t]);
  const validContract = config !== null;
  const savedConfigJson = useMemo(() => canonicalJson(parseConfig(savedConfig)), [savedConfig]);
  const hasUnsavedChanges = configReady && (config === null || canonicalJson(config) !== savedConfigJson);
  const hasCustomOutput = draft.output.mode === "advanced"
    ? draft.output.json.trim().length > 0
    : draft.output.fields.length > 0 || draft.output.customized;
  const hasValidDraft = draft.blocks.length > 0
    && validContract
    && draft.blocks.some((block) => block.enabled)
    && draft.blocks.every((block) => (!block.enabled || block.value.trim().length > 0) && [...block.title].length <= 120 && !/[\p{Cc}]/u.test(block.title));
  const working = loadingList || loadingConfig || saving || resetting;
  const actionsDisabled = working || !promptListReady;
  const dirty = hasUnsavedChanges || saving || resetting;
  const failedPreviewBlock = previewError ? draft.blocks.find((block) =>
    previewError.includes(`模块 ${block.id} `) || previewError.includes(`模块 ${block.id}）`),
  ) : undefined;

  useEffect(() => {
    sampleSeqRef.current += 1;
    setSampleResult("");
    setSampleError(null);
    setSampleAction(null);
  }, [configScopeKey, draft, sample]);

  const checkSample = async () => {
    if (!selected || !config || !configReady || !hasValidDraft || (!hasCustomOutput && outputDefinitions.length === 0)) return;
    const sequence = ++sampleSeqRef.current;
    setSampleAction("check");
    setSampleError(null);
    setSampleResult("");
    try {
      const output = await promptAssemblyGet({
        call_key: selected.call_key,
        prompt_name: selected.prompt_name,
        project_id: projectId,
        preview_config: config,
        preview_output: JSON.parse(sample),
      });
      if (sampleSeqRef.current === sequence) setSampleResult(JSON.stringify(output.projected_output, null, 2));
    } catch (error) {
      if (sampleSeqRef.current === sequence) setSampleError(extractErrorMessage(error, t("settingsPrompt.assemblyPreviewFailed")));
    } finally {
      if (sampleSeqRef.current === sequence) setSampleAction(null);
    }
  };
  const visibleError = errorKind === "list"
    ? errorOwnerKey === promptName ? error : null
    : errorKind === "config" && errorOwnerKey === configScopeKey ? error : null;

  const discardDraft = useCallback(() => {
    if (saving || resetting) return false;
    previewSeqRef.current += 1;
    setDraft(savedConfig);
    setPreview(savedPreview.text);
    setPreviewError(savedPreview.error);
    setPreviewing(false);
    return true;
  }, [resetting, savedConfig, savedPreview, saving]);

  useDirty(PROMPT_ASSEMBLY_DIRTY_KEY, dirty, discardDraft, () => !saving && !resetting);

  const loadSummaries = useCallback(async (): Promise<boolean> => {
    const requestSeq = summarySeqRef.current + 1;
    summarySeqRef.current = requestSeq;
    setLoadingList(true);
    setError(null);
    setErrorKind(null);
    setErrorOwnerKey(null);
    setSummaries([]);
    setCallKey("");
    try {
      const items = await promptAssemblyList();
      if (summarySeqRef.current !== requestSeq) return false;
      setSummaries(items);
      return true;
    } catch (loadError) {
      if (summarySeqRef.current === requestSeq) {
        setError(extractErrorMessage(loadError, t("settingsPrompt.assemblyLoadFailed")));
        setErrorKind("list");
        setErrorOwnerKey(promptName);
      }
      return false;
    } finally {
      if (summarySeqRef.current === requestSeq) setLoadingList(false);
    }
  }, [promptName, t]);

  useEffect(() => {
    void loadSummaries();
    return () => {
      summarySeqRef.current += 1;
      scopeSeqRef.current += 1;
    };
  }, [loadSummaries, promptName]);

  useEffect(() => {
    if (!calls.some((item) => item.call_key === callKey)) {
      setCallKey(calls[0]?.call_key ?? "");
    }
  }, [callKey, calls]);

  const loadConfig = useCallback(async (): Promise<boolean> => {
    if (!selected) {
      scopeSeqRef.current += 1;
      loadedScopeKeyRef.current = null;
      setLoadedScopeKey(null);
      setLoadingConfig(false);
      setSavedConfig(emptyConfig);
      setDraft(emptyConfig);
      setSource("system_default");
      setProjectContext({});
      setSavedPreview(emptyPreview);
      setPreview("");
      setPreviewError(null);
      setPreviewing(false);
      return false;
    }
    const requestScopeKey = JSON.stringify([selected.prompt_name, selected.call_key, projectId]);
    if (activeScopeKeyRef.current !== requestScopeKey) return false;
    const keepCurrentScope = loadedScopeKeyRef.current === requestScopeKey;
    const requestSeq = scopeSeqRef.current + 1;
    scopeSeqRef.current = requestSeq;
    setLoadingConfig(true);
    setError(null);
    setErrorKind(null);
    setErrorOwnerKey(null);
    setPreviewError(null);
    setPreviewing(false);
    setSavedPreview(emptyPreview);
    setPreview("");
    if (!keepCurrentScope) {
      loadedScopeKeyRef.current = null;
      setLoadedScopeKey(null);
      setSavedConfig(emptyConfig);
      setDraft(emptyConfig);
      setSource("system_default");
      setProjectContext({});
    }
    try {
      const output = await promptAssemblyGet({
        call_key: selected.call_key,
        prompt_name: selected.prompt_name,
        project_id: projectId,
      });
      if (scopeSeqRef.current !== requestSeq || activeScopeKeyRef.current !== requestScopeKey) return false;
      const config = cloneConfig(output);
      setOutputDefinitions(output.output_definitions);
      setTemplateSources(output.template_sources);
      setSavedConfig(config);
      setDraft(config);
      setSource(output.source);
      setProjectContext(asJsonRecord(output.project_context) ?? {});
      setSavedPreview({ text: output.rendered_preview, error: output.preview_error });
      setPreview(output.rendered_preview);
      setPreviewError(output.preview_error);
      loadedScopeKeyRef.current = requestScopeKey;
      setLoadedScopeKey(requestScopeKey);
      return true;
    } catch (loadError) {
      if (scopeSeqRef.current === requestSeq) {
        setError(extractErrorMessage(loadError, t("settingsPrompt.assemblyLoadFailed")));
        setErrorKind("config");
        setErrorOwnerKey(requestScopeKey);
      }
      return false;
    } finally {
      if (scopeSeqRef.current === requestSeq) setLoadingConfig(false);
    }
  }, [projectId, selected, t]);

  useEffect(() => {
    void loadConfig();
  }, [loadConfig]);

  useEffect(() => {
    if (!selected || loadingConfig || !configReady || saving || resetting) {
      setPreviewing(false);
      return;
    }
    const requestSeq = ++previewSeqRef.current;
    setPreviewError(null);
    if (!hasUnsavedChanges) {
      setPreview(savedPreview.text);
      setPreviewError(savedPreview.error);
      setPreviewing(false);
      return;
    }
    if (!hasValidDraft || !config) {
      setPreview("");
      setPreviewing(false);
      return;
    }

    setPreviewing(true);
    const timer = window.setTimeout(() => {
      promptAssemblyGet({
        call_key: selected.call_key,
        prompt_name: selected.prompt_name,
        project_id: projectId,
        preview_config: config,
      })
        .then((output) => {
          if (previewSeqRef.current === requestSeq) {
            setProjectContext(asJsonRecord(output.project_context) ?? {});
            setTemplateSources(output.template_sources);
            setPreview(output.rendered_preview);
          }
        })
        .catch((previewFailure: unknown) => {
          if (previewSeqRef.current === requestSeq) {
            setPreviewError(
              extractErrorMessage(previewFailure, t("settingsPrompt.assemblyPreviewFailed")),
            );
          }
        })
        .finally(() => {
          if (previewSeqRef.current === requestSeq) setPreviewing(false);
        });
    }, 180);
    return () => {
      window.clearTimeout(timer);
      previewSeqRef.current += 1;
    };
  }, [configReady, hasUnsavedChanges, hasValidDraft, config, loadingConfig, projectId, resetting, savedPreview, saving, selected, t]);

  const updateBlock = (blockId: string, update: Partial<PromptAssemblyBlock>) => {
    if (!promptListReady || !configReady || working) return;
    setDraft((current) => ({
      ...current,
      blocks: current.blocks.map((block) =>
        block.id === blockId ? { ...block, ...update } : block,
      ),
    }));
  };

  const convertTemplate = (blockId: string) => {
    const block = draft.blocks.find((item) => item.id === blockId);
    const source = templateSources.find((item) => item.name === block?.value);
    if (!block || !source || working) return;
    const sections = splitTemplateSections({ ...source, title: block.title || source.title }, block.enabled);
    if (draft.blocks.length - 1 + sections.length > MAX_PROMPT_ASSEMBLY_BLOCKS) {
      addToast(t("settingsPrompt.assemblyBlockLimitReached", { count: MAX_PROMPT_ASSEMBLY_BLOCKS }), "error");
      return;
    }
    setDraft((current) => ({ ...current, blocks: current.blocks.flatMap((item) => item.id === blockId ? sections : [item]) }));
  };

  const updateOutputDescription = (index: number, path: string[], description: string) => {
    setDraft((current) => {
      if (current.output.mode !== "builder") return current;
      const definitions = structuredClone(current.output.definitions);
      let schema = definitions[index].schema as Record<string, unknown>;
      for (const part of path) schema = schema[part] as Record<string, unknown>;
      schema.description = description;
      return { ...current, output: { ...current.output, definitions, customized: true } };
    });
  };

  const updateOutputFields = (update: (fields: OutputFieldDraft[]) => OutputFieldDraft[]) => {
    setDraft((current) => current.output.mode === "builder" ? { ...current, output: { ...current.output, fields: update(current.output.fields) } } : current);
  };

  const addOutputField = () => {
    updateOutputFields((fields) => [...fields, newOutputField()]);
  };

  const updateOutputField = (fieldId: string, update: Partial<OutputFieldDraft>) => {
    updateOutputFields((fields) => fields.map((field) => {
      if (field.id !== fieldId) return field;
      return { ...field, ...update };
    }));
  };

  const deleteOutputField = (fieldId: string) => {
    updateOutputFields((fields) => fields.filter((field) => field.id !== fieldId));
  };

  const switchToAdvancedOutput = () => {
    if (!validContract) return;
    const contract = config.output_contract;
    setDraft((current) => ({ ...current, output: { mode: "advanced", json: contract ? JSON.stringify(contract, null, 2) : "" } }));
  };

  const resetOutputToDefault = () => {
    setDraft((current) => ({ ...current, output: loadOutputDraft(null, outputDefinitions) }));
  };

  const startSimpleOutputBuilder = () => {
    if (draft.output.mode !== "advanced") return;
    if (!config) {
      addToast(t("settingsPrompt.outputContractInvalid"), "error");
      return;
    }
    const output = loadOutputDraft(config.output_contract, outputDefinitions);
    if (output.mode !== "builder") {
      addToast(t("settingsPrompt.advancedOutputCannotConvert"), "info");
      return;
    }
    setDraft((current) => ({ ...current, output }));
  };

  const generateSample = async () => {
    if (!config || outputDefinitions.length === 0) return;
    const sequence = ++sampleSeqRef.current;
    setSampleAction("generate");
    setSampleResult("");
    setSampleError(null);
    try {
      // Each stage's local references belong to its own schema document.
      const value = await sampleForSchema(config.output_contract?.schema ?? outputDefinitions[0].schema);
      if (sampleSeqRef.current === sequence) setSample(JSON.stringify(value, null, 2));
    } catch (error) {
      if (sampleSeqRef.current === sequence) setSampleError(extractErrorMessage(error, t("settingsPrompt.outputSampleGenerationFailed")));
    } finally {
      if (sampleSeqRef.current === sequence) setSampleAction(null);
    }
  };

  const addBlock = (kind: "template" | "variable") => {
    if (!selected || !promptListReady || !configReady || working) return;
    const option =
      kind === "template"
        ? selected.available_templates[0]?.name
        : selected.variables[0] ?? (projectId ? selected.project_context_variables[0] : undefined);
    if (!option) {
      addToast(t(kind === "template" ? "settingsPrompt.assemblyNoTemplates" : "settingsPrompt.assemblyVariableSelect"), "error");
      return;
    }
    setDraft((current) => current.blocks.length >= MAX_PROMPT_ASSEMBLY_BLOCKS ? current : ({
      ...current,
      blocks: [
        ...current.blocks,
        { id: crypto.randomUUID(), title: "", kind, value: option, enabled: true },
      ],
    }));
  };

  const toggleProjectContext = (key: string) => {
    if (!projectId || !selected || !promptListReady || !configReady || working) return;
    const alreadyIncluded = draft.blocks.some(
      (block) => block.kind === "variable" && block.value === key,
    );
    if (!alreadyIncluded && draft.blocks.length >= MAX_PROMPT_ASSEMBLY_BLOCKS) {
      addToast(t("settingsPrompt.assemblyBlockLimitReached", { count: MAX_PROMPT_ASSEMBLY_BLOCKS }), "info");
      return;
    }
    setDraft((current) => {
      const hasBlock = current.blocks.some(
        (block) => block.kind === "variable" && block.value === key,
      );
      if (hasBlock) {
        return {
          ...current,
          blocks: current.blocks.filter(
            (block) => !(block.kind === "variable" && block.value === key),
          ),
        };
      }
      if (current.blocks.length >= MAX_PROMPT_ASSEMBLY_BLOCKS) return current;
      return {
        ...current,
        blocks: [
          ...current.blocks,
          { id: crypto.randomUUID(), title: "", kind: "variable", value: key, enabled: true },
        ],
      };
    });
  };

  const moveBlock = (index: number, offset: -1 | 1) => {
    if (!promptListReady || !configReady || working) return;
    setDraft((current) => {
      let target = index + offset;
      const isReference = current.blocks[index].kind === "variable";
      while (target >= 0 && target < current.blocks.length && (current.blocks[target].kind === "variable") !== isReference) target += offset;
      if (target < 0 || target >= current.blocks.length) return current;
      const blocks = [...current.blocks];
      [blocks[index], blocks[target]] = [blocks[target], blocks[index]];
      return { ...current, blocks };
    });
  };

  const deleteBlock = (blockId: string) => {
    if (!promptListReady || !configReady || working) return;
    setDraft((current) => ({
      ...current,
      blocks: current.blocks.filter((block) => block.id !== blockId),
    }));
  };

  const save = async () => {
    if (!selected || !config || !promptListReady || !configReady || !hasUnsavedChanges || !hasValidDraft || working) return;
    const requestScopeKey = configScopeKey;
    const requestPromptListRevision = promptListRevision;
    setSaving(true);
    try {
      await promptAssemblySave({
        call_key: selected.call_key,
        prompt_name: selected.prompt_name,
        project_id: projectId,
        config,
      });
      if (
        activeScopeKeyRef.current !== requestScopeKey ||
        activePromptListRevisionRef.current !== requestPromptListRevision ||
        !promptListReady
      ) return;
      setSavedConfig(draft);
      setSource(projectId == null ? "global" : "project");
      setSavedPreview(emptyPreview);
      setPreview("");
      addToast(t("settingsPrompt.assemblySaved"), "success");
      await loadConfig();
    } catch (saveError) {
      addToast(extractErrorMessage(saveError, t("settingsPrompt.assemblySaveFailed")), "error");
    } finally {
      setSaving(false);
    }
  };

  const reset = async () => {
    if (!selected || !promptListReady || !configReady || working) return;
    const requestScopeKey = configScopeKey;
    const requestPromptListRevision = promptListRevision;
    if (hasUnsavedChanges) {
      const discard = await confirmDialog({
        title: t("common.unsavedChangesTitle"),
        message: t("common.unsavedChangesMessage", {
          name: t("settingsPrompt.assembly"),
          action: t("settingsPrompt.assemblyResetAction"),
        }),
        confirmText: t("common.discardDraft"),
        dialogType: "warning",
      });
      if (!discard) return;
      if (
        activeScopeKeyRef.current !== requestScopeKey ||
        activePromptListRevisionRef.current !== requestPromptListRevision ||
        !promptListReady
      ) {
        addToast(t("common.listChangedRetry"), "info");
        return;
      }
    }
    setResetting(true);
    try {
      await promptAssemblyReset({
        call_key: selected.call_key,
        prompt_name: selected.prompt_name,
        project_id: projectId,
      });
      if (
        activeScopeKeyRef.current !== requestScopeKey ||
        activePromptListRevisionRef.current !== requestPromptListRevision ||
        !promptListReady
      ) return;
      loadedScopeKeyRef.current = null;
      setLoadedScopeKey(null);
      setSavedConfig(emptyConfig);
      setDraft(emptyConfig);
      setSource("system_default");
      setProjectContext({});
      setSavedPreview(emptyPreview);
      setPreview("");
      addToast(t("settingsPrompt.assemblyReset"), "success");
      await loadConfig();
    } catch (resetError) {
      addToast(extractErrorMessage(resetError, t("settingsPrompt.assemblyResetFailed")), "error");
    } finally {
      setResetting(false);
    }
  };

  const sourceLabel = t(
    source === "project"
      ? "settingsPrompt.assemblySourceProject"
      : source === "global"
        ? "settingsPrompt.assemblySourceGlobal"
        : "settingsPrompt.assemblySourceDefault",
  );

  const confirmScopeChange = async (action: () => void) => {
    const requestScopeKey = configScopeKey;
    const requestPromptListRevision = promptListRevision;
    if (hasUnsavedChanges) {
      const discard = await confirmDialog({
        title: t("common.unsavedChangesTitle"),
        message: t("common.unsavedChangesMessage", {
          name: t("settingsPrompt.assembly"),
          action: t("settingsPrompt.switchPrompt"),
        }),
        confirmText: t("common.discardDraft"),
        dialogType: "warning",
      });
      if (!discard) return;
      if (
        activeScopeKeyRef.current !== requestScopeKey ||
        activePromptListRevisionRef.current !== requestPromptListRevision ||
        !promptListReady
      ) {
        addToast(t("common.listChangedRetry"), "info");
        return;
      }
    }
    action();
  };

  const retryConfig = () => {
    if (!promptListReady) {
      addToast(t("common.listChangedRetry"), "info");
      return;
    }
    void confirmScopeChange(() => { void loadConfig(); });
  };

  return (
    <section className="min-w-0 py-3">
      <div className="flex min-w-0 flex-wrap items-center gap-2">
        <h4 className="min-w-0 flex-1 text-xs font-semibold text-book-text-main">
          {t("settingsPrompt.assembly")}
        </h4>
        {selected && configReady ? (
          <span className="max-w-full truncate text-small text-book-text-muted" title={sourceLabel}>
            {sourceLabel}
          </span>
        ) : null}
      </div>

      {loadingList ? (
        <div className="flex min-h-12 items-center gap-2 text-small text-book-text-muted">
          <LoadingSpinner size="sm" />
          {t("settingsPrompt.loading")}
        </div>
      ) : visibleError && errorKind === "list" && calls.length === 0 ? (
        <div role="alert" className="flex flex-wrap items-center gap-2 py-2 text-small text-error">
          <span className="min-w-0 flex-1">{visibleError}</span>
          <BookButton variant="secondary" size="sm" onClick={() => void loadSummaries()} disabled={working}>
            <RefreshCw size={12} />{t("common.retry")}
          </BookButton>
        </div>
      ) : !selected ? (
        <div className="py-2 text-small text-book-text-muted">{t("settingsPrompt.assemblyEmpty")}</div>
      ) : (
        <div className="mt-2 grid min-w-0 gap-2">
          <div className="grid min-w-0 gap-2 sm:grid-cols-[minmax(0,1fr)_minmax(12rem,0.6fr)]">
            <label className="grid min-w-0 gap-1 text-small text-book-text-muted">
              <span>{t("settingsPrompt.assemblyCall")}</span>
              <ThemedSelect
                className="pyqt-input min-w-0 w-full"
                value={selected.call_key}
                title={selected.call_key}
                aria-label={t("settingsPrompt.assemblyCall")}
                disabled={actionsDisabled}
                onChange={(value) => void confirmScopeChange(() => setCallKey(value))}
              >
                {calls.map((call) => (
                  <option key={call.call_key} value={call.call_key} title={call.call_key}>
                    {callOptionLabel(call.call_key, t)}
                  </option>
                ))}
              </ThemedSelect>
            </label>
            <label className="grid min-w-0 gap-1 text-small text-book-text-muted">
              <span>{t("settingsPrompt.apply")}</span>
              <PromptProjectSelect
                value={projectId}
                onChange={(nextProjectId) => void confirmScopeChange(() => setProjectId(nextProjectId))}
                disabled={actionsDisabled}
                allowEmpty
                requireEditor
                ariaLabel={t("settingsPrompt.apply")}
              />
            </label>
          </div>

          {visibleError && errorKind === "config" ? (
            <div role="alert" className="flex flex-wrap items-center gap-2 text-small text-error">
              <span className="min-w-0 flex-1">{visibleError}</span>
              <BookButton variant="secondary" size="sm" onClick={retryConfig} disabled={working}>
                <RefreshCw size={12} />{t("common.retry")}
              </BookButton>
            </div>
          ) : null}

          {configReady ? (
            <>
          {previewError && <div role="alert" className="min-w-0 rounded border border-error/30 p-3 text-small text-error">
            <p>{failedPreviewBlock
              ? t("settingsPrompt.assemblySectionPreviewNeedsFix", { name: failedPreviewBlock.title || t("settingsPrompt.promptSectionNumber", { number: draft.blocks.indexOf(failedPreviewBlock) + 1 }) })
              : t("settingsPrompt.assemblyPreviewNeedsFix")}</p>
            {failedPreviewBlock && <BookButton variant="secondary" size="sm" className="mt-2" onClick={() => {
              setEditorTab(failedPreviewBlock.kind === "variable" ? "context" : "instructions");
              requestAnimationFrame(() => {
                const section = document.getElementById(`prompt-section-${failedPreviewBlock.id}`);
                const input = section?.querySelector<HTMLElement>("textarea") ?? section?.querySelector<HTMLElement>('[role="combobox"]') ?? section?.querySelector<HTMLElement>("input");
                input?.focus();
              });
            }}>{t("settingsPrompt.assemblyEditFailedSection")}</BookButton>}
            <details className="mt-2 min-w-0"><summary className="cursor-pointer">{t("settingsPrompt.outputErrorDetails")}</summary>
              <p className="mt-1 break-words [overflow-wrap:anywhere]">{previewError}</p>
            </details>
          </div>}
          <div className="grid min-w-0 grid-cols-4 border-b border-book-border/45" role="tablist" aria-label={t("settingsPrompt.promptParts")}>
            {(["instructions", "context", "output", "preview"] as const).map((tab, index, tabs) => <button
              key={tab} type="button" role="tab" id={`${editorId}-${tab}-tab`} aria-controls={`${editorId}-${tab}`} aria-selected={editorTab === tab}
              tabIndex={editorTab === tab ? 0 : -1}
              className={`min-w-0 border-b-2 px-2 py-2.5 text-small font-medium ${editorTab === tab ? "border-book-primary text-book-primary" : "border-transparent text-book-text-muted"}`}
              onClick={() => setEditorTab(tab)}
              onKeyDown={(event) => {
                const next = event.key === "ArrowRight" ? (index + 1) % tabs.length : event.key === "ArrowLeft" ? (index + tabs.length - 1) % tabs.length : event.key === "Home" ? 0 : event.key === "End" ? tabs.length - 1 : null;
                if (next === null) return;
                event.preventDefault(); setEditorTab(tabs[next]);
                document.getElementById(`${editorId}-${tabs[next]}-tab`)?.focus();
              }}
            >{t(`settingsPrompt.part_${tab}`)}</button>)}
          </div>
          <div role="tabpanel" id={`${editorId}-context`} aria-labelledby={`${editorId}-context-tab`} hidden={editorTab !== "context"}>
          <section className="min-w-0 rounded-md border border-book-border/45 bg-book-bg-secondary/20">
            <div className="flex min-w-0 flex-wrap items-center justify-between gap-2 border-b border-book-border/40 px-3 py-2">
              <div className="min-w-0">
                <h5 className="text-xs font-semibold text-book-text-main">
                  {t("settingsPrompt.projectContext")}
                </h5>
                <p className="mt-0.5 text-caption text-book-text-muted">
                  {projectId
                    ? t("settingsPrompt.projectContextHint")
                    : t("settingsPrompt.projectContextSelectProject")}
                </p>
              </div>
              {projectId ? (
                <span className="shrink-0 text-caption text-book-text-muted">
                  {contextVariables.length} {t("settingsPrompt.projectContextAvailable")}
                </span>
              ) : null}
            </div>
            {projectId ? (
              <div className="grid min-w-0 divide-y divide-book-border/30 sm:grid-cols-2 sm:divide-x sm:divide-y-0">
                {contextVariables.map((key) => {
                  const field = projectContextField(key);
                  const checked = draft.blocks.some(
                    (block) => block.kind === "variable" && block.value === key,
                  );
                  const value = displayContextValue(projectContext[field], t("common.none"));
                  const expandable = value.length > 180;
                  return (
                    <div
                      key={key}
                      className={`min-w-0 px-3 py-2.5 ${checked ? "bg-book-accent/8" : ""}`}
                    >
                      <label className="flex min-w-0 cursor-pointer items-start gap-2">
                        <input
                          type="checkbox"
                          className="mt-0.5 shrink-0"
                          checked={checked}
                          disabled={actionsDisabled}
                          onChange={() => toggleProjectContext(key)}
                          aria-label={projectContextLabels[field] ?? field}
                        />
                        <span className="min-w-0 truncate text-small font-medium text-book-text-main">
                          {projectContextLabels[field] ?? field}
                        </span>
                      </label>
                      {expandable ? (
                        <details className="ml-6 mt-1 min-w-0 text-caption text-book-text-muted">
                          <summary className="cursor-pointer select-none">
                            <span className="line-clamp-2 whitespace-pre-wrap break-words">
                              {value}
                            </span>
                          </summary>
                          <pre className="mt-1 max-h-48 overflow-auto whitespace-pre-wrap break-words rounded border border-book-border/35 p-2 font-mono text-caption [overflow-wrap:anywhere]">
                            {value}
                          </pre>
                        </details>
                      ) : (
                        <span className="ml-6 mt-1 block whitespace-pre-wrap break-words text-caption text-book-text-muted">
                          {value}
                        </span>
                      )}
                    </div>
                  );
                })}
              </div>
            ) : null}
          </section>
          <div className="mt-3 grid min-w-0 gap-3">
            {draft.blocks.filter((block) => block.kind === "variable").map((block, index, references) => <PromptSectionEditor key={block.id}
              block={block} index={index} count={references.length} summary={selected} projectContextEnabled={projectId != null} disabled={!configReady || working}
              onChange={(update) => updateBlock(block.id, update)}
              onMove={(offset) => moveBlock(draft.blocks.indexOf(block), offset)} onDelete={() => deleteBlock(block.id)} />)}
          </div>
          <BookButton variant="secondary" size="sm" className="mt-3" onClick={() => addBlock("variable")} disabled={working || draft.blocks.length >= MAX_PROMPT_ASSEMBLY_BLOCKS || (selected.variables.length === 0 && !projectId)}>
            <Plus size={13} />{t("settingsPrompt.assemblyAddVariable")}
          </BookButton>
          </div>

          <div role="tabpanel" id={`${editorId}-instructions`} aria-labelledby={`${editorId}-instructions-tab`} hidden={editorTab !== "instructions"}>
          <div className="mb-3 border-l-2 border-book-primary/40 py-1 pl-3">
            <p className="text-small font-medium text-book-text-main">{t("settingsPrompt.currentWorkflowStep")}</p>
            <p className="mt-1 text-small text-book-text-sub">{promptDescription}</p>
          </div>
          <div className="mb-3 flex min-w-0 flex-wrap items-center gap-2">
            <ThemedSelect value="" aria-label={t("settingsPrompt.addPromptSection")} disabled={working || draft.blocks.length >= MAX_PROMPT_ASSEMBLY_BLOCKS}
              onChange={(preset) => setDraft((current) => ({ ...current, blocks: [...current.blocks, { id: crypto.randomUUID(), title: preset, kind: "custom", value: "", enabled: true }] }))}>
              <option value="" disabled>{t("settingsPrompt.addPromptSection")}</option>
              {(["role", "goal", "steps", "requirements", "examples", "custom"] as const).map((preset) => <option key={preset} value={t(`settingsPrompt.section_${preset}`)}>{t(`settingsPrompt.section_${preset}`)}</option>)}
            </ThemedSelect>
            <BookButton variant="ghost" size="sm" onClick={() => addBlock("template")} disabled={working || draft.blocks.length >= MAX_PROMPT_ASSEMBLY_BLOCKS}>{t("settingsPrompt.assemblyAddTemplate")}</BookButton>
          </div>
          <div className="grid min-w-0 gap-3">
            {draft.blocks.filter((block) => block.kind !== "variable").map((block, index, instructions) => (
              <PromptSectionEditor
                key={block.id}
                block={block}
                index={index}
                count={instructions.length}
                summary={selected}
                projectContextEnabled={projectId != null}
                disabled={!configReady || working}
                source={templateSources.find((source) => source.name === block.value)}
                onConvert={() => convertTemplate(block.id)}
                onChange={(update) => updateBlock(block.id, update)}
                onMove={(offset) => moveBlock(draft.blocks.indexOf(block), offset)}
                onDelete={() => deleteBlock(block.id)}
              />
            ))}
            {loadingConfig ? (
              <div className="flex min-h-12 items-center gap-2 text-small text-book-text-muted">
                <LoadingSpinner size="sm" />
                {t("settingsPrompt.loading")}
              </div>
            ) : draft.blocks.length === 0 ? (
              <div className="border-y border-book-border/35 py-3 text-small text-book-text-muted">
                {t("settingsPrompt.assemblyEmpty")}
              </div>
            ) : null}
          </div>
          </div>

          <div role="tabpanel" id={`${editorId}-output`} aria-labelledby={`${editorId}-output-tab`} hidden={editorTab !== "output"}>
          <section className="min-w-0 rounded-md border border-book-border/45 bg-book-bg-secondary/15">
            {editorTab === "output" && <RequiredOutputFields definitions={draft.output.mode === "builder" ? draft.output.definitions : outputDefinitions} disabled={working || draft.output.mode === "advanced"} onDescriptionChange={updateOutputDescription} />}
            <div className="flex min-w-0 flex-wrap items-start justify-between gap-3 border-b border-book-border/40 px-3 py-3">
              <div className="min-w-0">
                <h5 className="flex items-center gap-1.5 text-sm font-semibold text-book-text-main">
                  <span>{t("settingsPrompt.outputContract")}</span>
                </h5>
                <p className="mt-1 max-w-2xl text-small leading-relaxed text-book-text-muted">
                  {t("settingsPrompt.outputBuilderIntro")}
                </p>
              </div>
              <div className="flex shrink-0 flex-wrap gap-2">
                {draft.output.mode === "builder" ? (
                  <>
                    <BookButton variant="secondary" size="sm" onClick={addOutputField} disabled={!configReady || working || outputDefinitions.length === 0}>
                      <Plus size={13} />{t("settingsPrompt.addOutputField")}
                    </BookButton>
                    <BookButton variant="ghost" size="sm" onClick={switchToAdvancedOutput} disabled={!configReady || working || !validContract}>
                      <Code2 size={13} />{t("settingsPrompt.openAdvancedOutput")}
                    </BookButton>
                  </>
                ) : (
                  <BookButton variant="secondary" size="sm" onClick={startSimpleOutputBuilder} disabled={!configReady || working}>
                    <Plus size={13} />{t("settingsPrompt.startSimpleOutputBuilder")}
                  </BookButton>
                )}
              </div>
            </div>

            {draft.output.mode === "builder" ? (
              <div className="grid min-w-0 gap-3 p-3">
                {draft.output.fields.map((field, index) => (
                  <OutputFieldCard
                    key={field.id}
                    field={field}
                    index={index}
                    disabled={!configReady || working}
                    onChange={(update) => updateOutputField(field.id, update)}
                    onDelete={() => deleteOutputField(field.id)}
                  />
                ))}
                {draft.output.fields.length === 0 ? (
                  <div className="rounded-md border border-dashed border-book-border/60 px-3 py-5 text-center">
                    <p className="text-sm font-medium text-book-text-main">{t("settingsPrompt.outputFieldsEmpty")}</p>
                    <p className="mt-1 text-small text-book-text-muted">{t("settingsPrompt.outputFieldsEmptyHint")}</p>
                    <BookButton variant="secondary" size="sm" className="mt-3" onClick={addOutputField} disabled={!configReady || working || outputDefinitions.length === 0}>
                      <Plus size={13} />{t("settingsPrompt.addOutputField")}
                    </BookButton>
                  </div>
                ) : null}
                {!validContract && contractError ? (
                  <p role="alert" className="text-small text-error">{contractError}</p>
                ) : null}
                <div className="flex flex-wrap items-center justify-between gap-2 border-t border-book-border/35 pt-2">
                  {hasCustomOutput ? (
                    <BookButton variant="secondary" size="sm" disabled={working} onClick={resetOutputToDefault}>
                      <RotateCcw size={13} />{t("settingsPrompt.useDefaultOutput")}
                    </BookButton>
                  ) : null}
                </div>
              </div>
            ) : (
              <div className="grid min-w-0 gap-3 p-3">
                <div className="rounded-md border border-warning/30 bg-warning/5 px-3 py-2 text-small leading-relaxed text-book-text-muted">
                  {t("settingsPrompt.advancedOutputHint")}
                </div>
                <label className="grid min-w-0 gap-1.5 text-small text-book-text-sub">
                  {t("settingsPrompt.outputContractJson")}
                  <textarea
                    className="pyqt-input min-h-64 w-full resize-y font-mono text-small"
                    value={draft.output.json}
                    onChange={(event) => setDraft((current) => ({ ...current, output: { mode: "advanced", json: event.target.value } }))}
                    disabled={!configReady || working}
                    spellCheck={false}
                    placeholder={t("settingsPrompt.outputContractPlaceholder")}
                    aria-invalid={!validContract}
                  />
                </label>
                {!validContract && <p role="alert" className="text-small text-error">{t("settingsPrompt.outputContractInvalid")}</p>}
                {hasCustomOutput && <BookButton variant="secondary" size="sm" className="justify-self-start" disabled={working} onClick={resetOutputToDefault}><RotateCcw size={13} />{t("settingsPrompt.useDefaultOutput")}</BookButton>}
              </div>
            )}

            <details className="border-t border-book-border/35 px-3 py-2.5">
              <summary className="cursor-pointer text-small font-medium text-book-text-main">{t("settingsPrompt.outputSampleSection")}</summary>
              <div className="mt-3 grid min-w-0 gap-2.5">
                {draft.output.mode === "builder" && outputDefinitions.length > 0 ? (
                  <BookButton
                    variant="ghost"
                    size="sm"
                    className="justify-self-start"
                    disabled={working || checkingSample || !hasValidDraft}
                    onClick={generateSample}
                  >
                    {sampleAction === "generate" && <LoadingSpinner size="sm" />}{t("settingsPrompt.generateOutputSample")}
                  </BookButton>
                ) : null}
                <label className="grid min-w-0 gap-1.5 text-small text-book-text-sub">
                  {t("settingsPrompt.outputSample")}
                  <textarea
                    className="pyqt-input min-h-32 w-full resize-y font-mono text-small"
                    value={sample}
                    onChange={(event) => setSample(event.target.value)}
                    disabled={!configReady || working}
                    spellCheck={false}
                    placeholder={t("settingsPrompt.outputSamplePlaceholder")}
                  />
                </label>
                <div className="flex flex-wrap items-center gap-2">
                  <BookButton variant="secondary" size="sm" onClick={() => void checkSample()} disabled={!configReady || working || checkingSample || !hasValidDraft || (!hasCustomOutput && outputDefinitions.length === 0) || !sample.trim()}>
                    {sampleAction === "check" && <LoadingSpinner size="sm" />}{t("settingsPrompt.checkOutputSample")}
                  </BookButton>
                </div>
                {sampleError && <div role="alert" className="min-w-0 text-small text-error">
                  <p>{t("settingsPrompt.outputSampleInvalid")}</p>
                  <details className="mt-1 min-w-0"><summary className="cursor-pointer">{t("settingsPrompt.outputErrorDetails")}</summary>
                    <p className="mt-1 break-words [overflow-wrap:anywhere]">{sampleError}</p>
                  </details>
                </div>}
                {sampleResult && <div className="min-w-0">
                  <p className="mb-1 text-small text-book-text-sub">{t("settingsPrompt.projectedOutput")}</p>
                  <pre className="max-h-64 overflow-auto whitespace-pre-wrap break-words font-mono text-small [overflow-wrap:anywhere]">{sampleResult}</pre>
                </div>}
              </div>
            </details>
          </section>
          </div>

          <div role="tabpanel" id={`${editorId}-preview`} aria-labelledby={`${editorId}-preview-tab`} hidden={editorTab !== "preview"}>
          <section className="min-w-0 rounded-md border border-book-border/45 bg-book-bg-secondary/30">
            <div className="flex min-w-0 items-center justify-between gap-3 border-b border-book-border/40 px-3 py-2">
              <h5 className="text-xs font-semibold text-book-text-main">
                {t("settingsPrompt.assemblyPreview")}
              </h5>
              {previewing ? (
                <span className="inline-flex shrink-0 items-center gap-1.5 text-caption text-book-text-muted">
                  <LoadingSpinner size="sm" />
                  {t("settingsPrompt.assemblyPreviewUpdating")}
                </span>
              ) : null}
            </div>
            {!previewError && (
              <pre aria-live="polite" className="max-h-80 min-h-16 overflow-auto whitespace-pre-wrap break-words px-3 py-3 font-mono text-small leading-relaxed text-book-text-main [overflow-wrap:anywhere]">
                {preview || t("settingsPrompt.assemblyPreviewEmpty")}
              </pre>
            )}
            <p className="border-t border-book-border/35 px-3 py-2 text-caption text-book-text-muted">
              {t("settingsPrompt.assemblyPreviewHint")}
            </p>
          </section>
          </div>

          <div className="flex min-w-0 flex-col gap-2 sm:flex-row sm:flex-wrap sm:items-center">
            {draft.blocks.length >= MAX_PROMPT_ASSEMBLY_BLOCKS ? (
              <span role="status" className="min-w-0 text-small text-book-text-muted sm:flex-1">
                {t("settingsPrompt.assemblyBlockLimitReached", { count: MAX_PROMPT_ASSEMBLY_BLOCKS })}
              </span>
            ) : null}
            {hasUnsavedChanges ? (
              <span className="min-w-0 text-small text-warning sm:flex-1">
                {t("settingsPrompt.assemblyUnsaved")}
              </span>
            ) : null}
            {draft.blocks.length > 0 && !draft.blocks.some((block) => block.enabled) ? (
              <span className="min-w-0 text-small text-error sm:flex-1">
                {t("settingsPrompt.assemblyRequiresEnabledBlock")}
              </span>
            ) : null}
            {draft.blocks.some((block) => block.enabled && !block.value.trim()) ? (
              <button type="button" className="min-w-0 text-left text-small text-error sm:flex-1" onClick={() => setEditorTab("instructions")}>
                {t("settingsPrompt.assemblyRequiresBlockContent")}
              </button>
            ) : null}
            {!validContract ? <button type="button" className="min-w-0 text-left text-small text-error" onClick={() => setEditorTab("output")}>{t("settingsPrompt.completeOutputFields")}</button> : null}
            <div className="flex min-w-0 flex-wrap gap-2 sm:ml-auto">
              <BookButton variant="secondary" size="sm" onClick={() => void reset()} disabled={!configReady || working}>
                {resetting ? <LoadingSpinner size="sm" /> : <RotateCcw size={13} />}
                {t("settingsPrompt.assemblyResetAction")}
              </BookButton>
              <BookButton variant="primary" size="sm" onClick={() => void save()} disabled={!configReady || working || !hasUnsavedChanges || !hasValidDraft}>
                {saving ? <LoadingSpinner size="sm" /> : <Save size={13} />}
                {t("common.save")}
              </BookButton>
            </div>
          </div>
            </>
          ) : visibleError && errorKind === "config" ? null : (
            <div className="flex min-h-12 items-center gap-2 text-small text-book-text-muted">
              <LoadingSpinner size="sm" />{t("settingsPrompt.loading")}
            </div>
          )}
        </div>
      )}
    </section>
  );
};


const OutputFieldCard: React.FC<{
  field: OutputFieldDraft;
  index: number;
  disabled: boolean;
  onChange: (update: Partial<OutputFieldDraft>) => void;
  onDelete: () => void;
}> = ({ field, index, disabled, onChange, onDelete }) => {
  const { t } = useI18n();
  return (
    <article className="min-w-0 rounded-md border border-book-border/55 bg-book-bg-primary/45 p-3">
      <div className="mb-2 flex min-w-0 items-center justify-between gap-2">
        <div className="flex min-w-0 items-center gap-2">
          <span className="flex size-6 shrink-0 items-center justify-center rounded-full bg-book-accent/12 text-caption font-semibold text-book-accent">{index + 1}</span>
          <h6 className="min-w-0 truncate text-small font-semibold text-book-text-main">{t("settingsPrompt.outputFieldTitle")}</h6>
        </div>
        <button type="button" className="a4n-touch-target inline-flex size-8 shrink-0 items-center justify-center rounded border border-error/30 text-error disabled:opacity-40" title={t("settingsPrompt.outputFieldDelete")} aria-label={t("settingsPrompt.outputFieldDelete")} disabled={disabled} onClick={onDelete}>
          <Trash2 size={14} />
        </button>
      </div>
      <div className="grid min-w-0 gap-3 sm:grid-cols-2">
        <label className="grid min-w-0 gap-1 text-small text-book-text-sub">
          <span>{t("settingsPrompt.outputFieldName")}</span>
          <input
            className="pyqt-input min-w-0 w-full"
            value={field.name}
            disabled={disabled}
            onChange={(event) => onChange({ name: event.target.value })}
            placeholder={t("settingsPrompt.outputFieldNamePlaceholder")}
          />
        </label>
        <label className="grid min-w-0 gap-1 text-small text-book-text-sub">
          <span>{t("settingsPrompt.outputFieldType")}</span>
          <ThemedSelect className="pyqt-input min-w-0 w-full" value={field.type} disabled={disabled} onChange={(value) => onChange({ type: value as OutputFieldType })} aria-label={t("settingsPrompt.outputFieldType")}>
            <option value="text">{t("settingsPrompt.outputFieldTypeText")}</option>
            <option value="number">{t("settingsPrompt.outputFieldTypeNumber")}</option>
            <option value="boolean">{t("settingsPrompt.outputFieldTypeBoolean")}</option>
            <option value="text_list">{t("settingsPrompt.outputFieldTypeList")}</option>
          </ThemedSelect>
        </label>
      </div>
      <label className="mt-3 grid min-w-0 gap-1 text-small text-book-text-sub">
        <span>{t("settingsPrompt.outputFieldDescription")}</span>
        <textarea
          className="pyqt-input min-h-16 w-full resize-y"
          value={field.description}
          disabled={disabled}
          onChange={(event) => onChange({ description: event.target.value })}
          placeholder={t("settingsPrompt.outputFieldDescriptionPlaceholder")}
        />
      </label>
      <div className="mt-3 grid min-w-0 gap-1 text-small text-book-text-sub">
        <label className="flex min-w-0 items-center gap-2">
          <input type="checkbox" checked={field.required} disabled={disabled} onChange={(event) => onChange({ required: event.target.checked })} />
          <span>{t("settingsPrompt.outputFieldRequired")}</span>
        </label>
        <p className="ml-6 text-caption text-book-text-muted">{t("settingsPrompt.outputFieldRequiredHint")}</p>
      </div>
    </article>
  );
};
