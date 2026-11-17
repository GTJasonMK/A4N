import React, { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { ArrowDown, ArrowUp, Code2, Info, Plus, RefreshCw, RotateCcw, Save, Trash2 } from "lucide-react";
import { extractErrorMessage } from "../../../api";
import {
  promptAssemblyGet,
  promptAssemblyList,
  promptAssemblyReset,
  promptAssemblySave,
} from "../../../api/prompt";
import type {
  PromptAssemblyBlock,
  PromptAssemblyBlockKind,
  PromptAssemblyOutput,
  PromptAssemblySummary,
  PromptAssemblyConfig,
  CustomOutputContract,
  OutputProjection,
} from "../../../api/generated/host";
import { useToast } from "../../../components/feedback/Toast";
import { confirmDialog } from "../../../components/feedback/ConfirmDialog";
import { BookButton } from "../../../components/ui/BookButton";
import { LoadingSpinner } from "../../../components/ui/LoadingSpinner";
import { ThemedSelect } from "../../../components/ui/ThemedSelect";
import { PromptProjectSelect } from "./PromptProjectSelect";
import { useI18n } from "../../../i18n";
import { useDirty } from "../../../components/navigation/dirtyRegistry";

export const PROMPT_ASSEMBLY_DIRTY_KEY = "settings-prompt-assembly";

interface PromptAssemblyPanelProps {
  promptName: string;
  promptListReady: boolean;
  promptListRevision: number;
}

type OutputFieldType = "text" | "number" | "boolean" | "text_list";
type OutputEditorMode = "builder" | "advanced";

interface OutputFieldDraft {
  id: string;
  name: string;
  description: string;
  type: OutputFieldType;
  required: boolean;
  target: string;
}

type PromptAssemblyDraft = {
  blocks: PromptAssemblyBlock[];
  outputContract: string;
  outputFields: OutputFieldDraft[];
  outputMode: OutputEditorMode;
};

const emptyConfig: PromptAssemblyDraft = {
  blocks: [],
  outputContract: "",
  outputFields: [],
  outputMode: "builder",
};

const newOutputField = (index: number): OutputFieldDraft => ({
  id: crypto.randomUUID(),
  name: "字段" + index,
  description: "",
  type: "text",
  required: true,
  target: "字段" + index,
});

const pointerSegment = (value: string): string => value.replace(/~/g, "~0").replace(/\//g, "~1");
const unpointerSegment = (value: string): string => value.replace(/~1/g, "/").replace(/~0/g, "~");

const schemaForOutputField = (field: OutputFieldDraft): Record<string, unknown> => {
  const schema: Record<string, unknown> = field.type === "text_list"
    ? { type: "array", items: { type: "string" } }
    : { type: field.type === "text" ? "string" : field.type };
  if (field.description.trim()) schema.description = field.description.trim();
  return schema;
};

const sampleValueForField = (field: OutputFieldDraft): unknown => {
  switch (field.type) {
    case "number": return 1;
    case "boolean": return true;
    case "text_list": return ["示例内容"];
    default: return "示例内容";
  }
};

const setProjectionPath = (
  root: Extract<OutputProjection, { kind: "object" }>,
  target: string,
  source: string,
): void => {
  const segments = target.split(".").map((part) => part.trim()).filter(Boolean);
  if (segments.length === 0) throw new Error("至少填写一个要交给当前功能的字段");
  let current = root;
  segments.forEach((segment, index) => {
    const last = index === segments.length - 1;
    const existing = current.fields[segment];
    if (last) {
      if (existing) throw new Error("功能字段“" + target + "”重复");
      current.fields[segment] = { kind: "path", path: "/" + pointerSegment(source) };
      return;
    }
    if (existing && existing.kind !== "object") {
      throw new Error("功能字段“" + target + "”与其他字段冲突");
    }
    if (existing?.kind === "object") {
      current = existing;
    } else {
      const next: Extract<OutputProjection, { kind: "object" }> = { kind: "object", fields: {} };
      current.fields[segment] = next;
      current = next;
    }
  });
};

const buildOutputContract = (fields: OutputFieldDraft[]): CustomOutputContract | null => {
  if (fields.length === 0) return null;
  const properties: Record<string, unknown> = {};
  const required: string[] = [];
  const projection: Extract<OutputProjection, { kind: "object" }> = { kind: "object", fields: {} };
  const names = new Set<string>();
  let mapped = 0;
  fields.forEach((field) => {
    const name = field.name.trim();
    if (!name) throw new Error("字段名称不能为空");
    if (names.has(name)) throw new Error("字段“" + name + "”重复");
    names.add(name);
    properties[name] = schemaForOutputField(field);
    if (field.required) required.push(name);
    if (field.target.trim()) {
      setProjectionPath(projection, field.target, name);
      mapped += 1;
    }
  });
  if (mapped === 0) throw new Error("至少填写一个要交给当前功能的字段");
  return {
    schema: { type: "object", properties, required, additionalProperties: false },
    projection,
  };
};

const parseSimpleProjection = (
  projection: OutputProjection,
  prefix: string[],
  output: Map<string, string>,
): boolean => {
  if (projection.kind === "path") {
    if (!projection.path.startsWith("/") || projection.path.slice(1).includes("/")) return false;
    const source = unpointerSegment(projection.path.slice(1));
    if (!source || output.has(source)) return false;
    output.set(source, prefix.join("."));
    return true;
  }
  if (projection.kind !== "object") return false;
  return Object.entries(projection.fields).every(([key, value]) =>
    parseSimpleProjection(value, [...prefix, key], output),
  );
};

const contractToSimpleFields = (contract: CustomOutputContract | null): OutputFieldDraft[] | null => {
  if (!contract || !contract.schema || typeof contract.schema !== "object" || Array.isArray(contract.schema)) return null;
  const schema = contract.schema as Record<string, unknown>;
  const properties = schema.properties;
  if (!properties || typeof properties !== "object" || Array.isArray(properties)) return null;
  const mapping = new Map<string, string>();
  if (!parseSimpleProjection(contract.projection, [], mapping)) return null;
  const required = new Set(Array.isArray(schema.required) ? schema.required.filter((item): item is string => typeof item === "string") : []);
  const fields: OutputFieldDraft[] = [];
  for (const [name, rawSchema] of Object.entries(properties)) {
    if (!rawSchema || typeof rawSchema !== "object" || Array.isArray(rawSchema)) return null;
    const property = rawSchema as Record<string, unknown>;
    const type = property.type === "string"
      ? "text"
      : property.type === "number" || property.type === "integer"
        ? "number"
        : property.type === "boolean"
          ? "boolean"
          : property.type === "array" && (property.items as Record<string, unknown> | undefined)?.type === "string"
            ? "text_list"
            : null;
    if (!type) return null;
    fields.push({
      id: crypto.randomUUID(),
      name,
      description: typeof property.description === "string" ? property.description : "",
      type,
      required: required.has(name),
      target: mapping.get(name) ?? "",
    });
  }
  return fields;
};

const parseConfig = (draft: PromptAssemblyDraft): PromptAssemblyConfig => ({
  blocks: draft.blocks.map((block) => ({ ...block })),
  output_contract: draft.outputMode === "builder"
    ? buildOutputContract(draft.outputFields)
    : draft.outputContract.trim() ? JSON.parse(draft.outputContract) : null,
});
const MAX_PROMPT_ASSEMBLY_BLOCKS = 64;

const projectContextField = (key: string): string =>
  key.startsWith("project_info.") ? key.slice("project_info.".length) : key;

const objectValue = (value: unknown): Record<string, unknown> =>
  value && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : {};

const displayContextValue = (value: unknown, emptyLabel: string): string => {
  if (value == null || value === "") return emptyLabel;
  if (typeof value === "string") return value;
  return JSON.stringify(value, null, 2) ?? String(value);
};

const cloneConfig = (output: PromptAssemblyOutput): PromptAssemblyDraft => {
  const outputContract = output.config.output_contract;
  const outputFields = contractToSimpleFields(outputContract);
  return {
    blocks: output.config.blocks.map((block) => ({ ...block })),
    outputContract: outputContract ? JSON.stringify(outputContract, null, 2) : "",
    outputFields: outputFields ?? [],
    outputMode: outputContract && !outputFields ? "advanced" : "builder",
  };
};

const callOptionLabel = (
  callKey: string,
  t: (key: "settingsPrompt.assemblyGenericCall") => string,
): string => {
  if (callKey.startsWith("prompt:")) return t("settingsPrompt.assemblyGenericCall");
  const leaf = callKey.split(/::|\./).filter(Boolean).at(-1) ?? callKey;
  return leaf
    .replace(/_for_user_validated$/, "")
    .replace(/_(?:validated|request|task)$/, "")
    .replace(/_/g, " ");
};

export const PromptAssemblyPanel: React.FC<PromptAssemblyPanelProps> = ({
  promptName,
  promptListReady,
  promptListRevision,
}) => {
  const { addToast } = useToast();
  const { t } = useI18n();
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
  const [savedPreview, setSavedPreview] = useState("");
  const [preview, setPreview] = useState("");
  const [previewError, setPreviewError] = useState<string | null>(null);
  const [previewing, setPreviewing] = useState(false);
  const [sample, setSample] = useState("");
  const [sampleResult, setSampleResult] = useState("");
  const [sampleError, setSampleError] = useState<string | null>(null);
  const [checkingSample, setCheckingSample] = useState(false);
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
  const hasUnsavedChanges = configReady && JSON.stringify(draft) !== JSON.stringify(savedConfig);
  let validContract = true;
  let contractError = "";
  try {
    parseConfig(draft);
  } catch (error) {
    validContract = false;
    contractError = error instanceof Error ? error.message : "";
  }
  const outputFieldMissingDescription = draft.outputMode === "builder"
    && draft.outputFields.some((field) => !field.description.trim());
  const outputFieldMissingName = draft.outputMode === "builder"
    && draft.outputFields.some((field) => !field.name.trim());
  const hasCustomOutput = draft.outputMode === "advanced"
    ? draft.outputContract.trim().length > 0
    : draft.outputFields.length > 0;
  const hasValidDraft = draft.blocks.length > 0
    && validContract
    && !outputFieldMissingDescription
    && !outputFieldMissingName
    && draft.blocks.some((block) => block.enabled)
    && draft.blocks.every((block) => block.value.trim().length > 0);
  const working = loadingList || loadingConfig || saving || resetting;
  const actionsDisabled = working || !promptListReady;
  const dirty = hasUnsavedChanges || saving || resetting;

  useEffect(() => {
    sampleSeqRef.current += 1;
    setSampleResult("");
    setSampleError(null);
    setCheckingSample(false);
  }, [configScopeKey, draft, sample]);

  const checkSample = async () => {
    if (!selected || !configReady || !hasValidDraft || !hasCustomOutput) return;
    const sequence = ++sampleSeqRef.current;
    setCheckingSample(true);
    setSampleError(null);
    setSampleResult("");
    try {
      const output = await promptAssemblyGet({
        call_key: selected.call_key,
        prompt_name: selected.prompt_name,
        project_id: projectId,
        preview_config: parseConfig(draft),
        preview_output: JSON.parse(sample),
      });
      if (sampleSeqRef.current === sequence) setSampleResult(JSON.stringify(output.projected_output, null, 2));
    } catch (error) {
      if (sampleSeqRef.current === sequence) setSampleError(extractErrorMessage(error, t("settingsPrompt.assemblyPreviewFailed")));
    } finally {
      if (sampleSeqRef.current === sequence) setCheckingSample(false);
    }
  };
  const visibleError = errorKind === "list"
    ? errorOwnerKey === promptName ? error : null
    : errorKind === "config" && errorOwnerKey === configScopeKey ? error : null;

  const discardDraft = useCallback(() => {
    if (saving || resetting) return false;
    previewSeqRef.current += 1;
    setDraft(savedConfig);
    setPreview(savedPreview);
    setPreviewError(null);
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
      setSavedPreview("");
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
    setSavedPreview("");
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
      setSavedConfig(config);
      setDraft(config);
      setSource(output.source);
      setProjectContext(objectValue(output.project_context));
      setSavedPreview(output.rendered_preview);
      setPreview(output.rendered_preview);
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
      setPreview(savedPreview);
      setPreviewing(false);
      return;
    }
    if (!hasValidDraft) {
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
        preview_config: parseConfig(draft),
      })
        .then((output) => {
          if (previewSeqRef.current === requestSeq) {
            setProjectContext(objectValue(output.project_context));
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
  }, [configReady, hasUnsavedChanges, hasValidDraft, draft, loadingConfig, projectId, resetting, savedPreview, saving, selected, t]);

  const updateBlock = (blockId: string, update: Partial<PromptAssemblyBlock>) => {
    if (!promptListReady || !configReady || working) return;
    setDraft((current) => ({
      ...current,
      blocks: current.blocks.map((block) =>
        block.id === blockId ? { ...block, ...update } : block,
      ),
    }));
  };

  const updateOutputFields = (update: (fields: OutputFieldDraft[]) => OutputFieldDraft[]) => {
    setDraft((current) => {
      const outputFields = update(current.outputFields);
      let outputContract = "";
      try {
        const contract = buildOutputContract(outputFields);
        outputContract = contract ? JSON.stringify(contract, null, 2) : "";
      } catch {
        // Keep the field editor usable while the user is still filling the row.
      }
      return { ...current, outputMode: "builder", outputFields, outputContract };
    });
  };

  const addOutputField = () => {
    updateOutputFields((fields) => [...fields, newOutputField(fields.length + 1)]);
  };

  const updateOutputField = (fieldId: string, update: Partial<OutputFieldDraft>) => {
    updateOutputFields((fields) => fields.map((field) => {
      if (field.id !== fieldId) return field;
      const next = { ...field, ...update };
      if (update.name !== undefined && field.target === field.name) next.target = update.name;
      return next;
    }));
  };

  const deleteOutputField = (fieldId: string) => {
    updateOutputFields((fields) => fields.filter((field) => field.id !== fieldId));
  };

  const switchToAdvancedOutput = () => {
    setDraft((current) => {
      let outputContract = current.outputContract;
      if (current.outputMode === "builder") {
        try {
          const contract = buildOutputContract(current.outputFields);
          outputContract = contract ? JSON.stringify(contract, null, 2) : "";
        } catch {
          outputContract = "";
        }
      }
      return { ...current, outputMode: "advanced", outputContract };
    });
  };

  const resetOutputToDefault = () => {
    setDraft((current) => ({ ...current, outputMode: "builder", outputContract: "", outputFields: [] }));
  };

  const startSimpleOutputBuilder = () => {
    if (draft.outputMode !== "advanced") return;
    if (draft.outputContract.trim()) {
      try {
        const fields = contractToSimpleFields(JSON.parse(draft.outputContract) as CustomOutputContract);
        if (!fields) {
          addToast(t("settingsPrompt.advancedOutputCannotConvert"), "info");
          return;
        }
        setDraft((current) => ({ ...current, outputMode: "builder", outputFields: fields }));
        return;
      } catch {
        // An unsaved invalid JSON draft can be discarded when the user explicitly chooses the field list.
      }
    }
    setDraft((current) => ({ ...current, outputMode: "builder", outputContract: "", outputFields: [] }));
  };

  const addBlock = (kind: PromptAssemblyBlockKind) => {
    if (!selected || !promptListReady || !configReady || working) return;
    const option =
      kind === "template"
        ? selected.available_templates[0]?.name
        : kind === "variable"
          ? selected.variables[0] ?? (projectId ? selected.project_context_variables[0] : undefined)
          : "";
    if (!option && kind !== "custom") {
      addToast(t(kind === "template" ? "settingsPrompt.assemblyNoTemplates" : "settingsPrompt.assemblyVariableSelect"), "error");
      return;
    }
    setDraft((current) => ({
      ...current,
      blocks: [
        ...current.blocks,
        { id: crypto.randomUUID(), kind, value: option, enabled: true },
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
          { id: crypto.randomUUID(), kind: "variable", value: key, enabled: true },
        ],
      };
    });
  };

  const moveBlock = (index: number, offset: -1 | 1) => {
    if (!promptListReady || !configReady || working) return;
    setDraft((current) => {
      const target = index + offset;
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
    if (!selected || !promptListReady || !configReady || !hasUnsavedChanges || !hasValidDraft || working) return;
    const requestScopeKey = configScopeKey;
    const requestPromptName = promptName;
    const requestPromptListRevision = promptListRevision;
    const config = parseConfig(draft);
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
        promptName !== requestPromptName ||
        !promptListReady
      ) return;
      setSavedConfig(draft);
      setSource(projectId == null ? "global" : "project");
      setSavedPreview("");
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
    const requestPromptName = promptName;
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
        promptName !== requestPromptName ||
        !promptListReady
      ) return;
      loadedScopeKeyRef.current = null;
      setLoadedScopeKey(null);
      setSavedConfig(emptyConfig);
      setDraft(emptyConfig);
      setSource("system_default");
      setProjectContext({});
      setSavedPreview("");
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
          <section className="min-w-0 overflow-hidden rounded-md border border-book-border/45 bg-book-bg-secondary/20">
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

          <div className="grid min-w-0 gap-2">
            {draft.blocks.map((block, index) => (
              <AssemblyBlockRow
                key={block.id}
                block={block}
                index={index}
                count={draft.blocks.length}
                summary={selected}
                projectContextEnabled={projectId != null}
                disabled={!configReady || working}
                onChange={(update) => updateBlock(block.id, update)}
                onMove={(offset) => moveBlock(index, offset)}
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

          <section className="min-w-0 overflow-hidden rounded-md border border-book-border/45 bg-book-bg-secondary/15">
            <div className="flex min-w-0 flex-wrap items-start justify-between gap-3 border-b border-book-border/40 px-3 py-3">
              <div className="min-w-0">
                <h5 className="flex items-center gap-1.5 text-sm font-semibold text-book-text-main">
                  <span>{t("settingsPrompt.outputContract")}</span>
                  <span title={t("settingsPrompt.outputBuilderHint")}><Info size={14} className="text-book-text-muted" aria-hidden="true" /></span>
                </h5>
                <p className="mt-1 max-w-2xl text-small leading-relaxed text-book-text-muted">
                  {t("settingsPrompt.outputBuilderIntro")}
                </p>
              </div>
              <div className="flex shrink-0 flex-wrap gap-2">
                {draft.outputMode === "builder" ? (
                  <>
                    <BookButton variant="secondary" size="sm" onClick={addOutputField} disabled={!configReady || working}>
                      <Plus size={13} />{t("settingsPrompt.addOutputField")}
                    </BookButton>
                    <BookButton variant="ghost" size="sm" onClick={switchToAdvancedOutput} disabled={!configReady || working}>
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

            {draft.outputMode === "builder" ? (
              <div className="grid min-w-0 gap-3 p-3">
                {draft.outputFields.map((field, index) => (
                  <OutputFieldCard
                    key={field.id}
                    field={field}
                    index={index}
                    disabled={!configReady || working}
                    onChange={(update) => updateOutputField(field.id, update)}
                    onDelete={() => deleteOutputField(field.id)}
                  />
                ))}
                {draft.outputFields.length === 0 ? (
                  <div className="rounded-md border border-dashed border-book-border/60 px-3 py-5 text-center">
                    <p className="text-sm font-medium text-book-text-main">{t("settingsPrompt.outputFieldsEmpty")}</p>
                    <p className="mt-1 text-small text-book-text-muted">{t("settingsPrompt.outputFieldsEmptyHint")}</p>
                    <BookButton variant="secondary" size="sm" className="mt-3" onClick={addOutputField} disabled={!configReady || working}>
                      <Plus size={13} />{t("settingsPrompt.addOutputField")}
                    </BookButton>
                  </div>
                ) : null}
                {outputFieldMissingDescription ? (
                  <p role="alert" className="text-small text-warning">{t("settingsPrompt.outputFieldDescriptionRequired")}</p>
                ) : null}
                {outputFieldMissingName ? (
                  <p role="alert" className="text-small text-error">{t("settingsPrompt.outputFieldNameRequired")}</p>
                ) : null}
                {!validContract && contractError ? (
                  <p role="alert" className="text-small text-error">{contractError}</p>
                ) : null}
                <div className="flex flex-wrap items-center justify-between gap-2 border-t border-book-border/35 pt-2">
                  <p className="text-caption text-book-text-muted">{t("settingsPrompt.outputFieldMappingHint")}</p>
                  {hasCustomOutput ? (
                    <BookButton variant="ghost" size="sm" disabled={working} onClick={resetOutputToDefault}>
                      {t("settingsPrompt.useDefaultOutput")}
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
                    value={draft.outputContract}
                    onChange={(event) => setDraft((current) => ({ ...current, outputContract: event.target.value }))}
                    disabled={!configReady || working}
                    spellCheck={false}
                    placeholder={t("settingsPrompt.outputContractPlaceholder")}
                    aria-invalid={!validContract}
                  />
                </label>
                {!validContract && <p role="alert" className="text-small text-error">{t("settingsPrompt.outputContractInvalid")}</p>}
                {hasCustomOutput && <BookButton variant="ghost" size="sm" className="justify-self-start" disabled={working} onClick={resetOutputToDefault}>{t("settingsPrompt.useDefaultOutput")}</BookButton>}
              </div>
            )}

            <details className="border-t border-book-border/35 px-3 py-2.5">
              <summary className="cursor-pointer text-small font-medium text-book-text-main">{t("settingsPrompt.outputSampleSection")}</summary>
              <div className="mt-3 grid min-w-0 gap-2.5">
                {draft.outputMode === "builder" && draft.outputFields.length > 0 ? (
                  <BookButton
                    variant="ghost"
                    size="sm"
                    className="justify-self-start"
                    disabled={working}
                    onClick={() => setSample(JSON.stringify(Object.fromEntries(draft.outputFields.map((field) => [field.name.trim() || field.name, sampleValueForField(field)])), null, 2))}
                  >
                    {t("settingsPrompt.generateOutputSample")}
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
                  <BookButton variant="secondary" size="sm" onClick={() => void checkSample()} disabled={!configReady || working || checkingSample || !hasValidDraft || !hasCustomOutput || !sample.trim()}>
                    {checkingSample && <LoadingSpinner size="sm" />}{t("settingsPrompt.checkOutputSample")}
                  </BookButton>
                </div>
                {sampleError && <p role="alert" className="break-words text-small text-error">{sampleError}</p>}
                {sampleResult && <div className="min-w-0">
                  <p className="mb-1 text-small text-book-text-sub">{t("settingsPrompt.projectedOutput")}</p>
                  <pre className="max-h-64 overflow-auto whitespace-pre-wrap break-words font-mono text-small [overflow-wrap:anywhere]">{sampleResult}</pre>
                </div>}
              </div>
            </details>
          </section>

          <section className="min-w-0 overflow-hidden rounded-md border border-book-border/45 bg-book-bg-secondary/30">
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
            {previewError ? (
              <p role="alert" className="px-3 py-2 text-small text-error">{previewError}</p>
            ) : (
              <pre aria-live="polite" className="max-h-80 min-h-16 overflow-auto whitespace-pre-wrap break-words px-3 py-3 font-mono text-small leading-relaxed text-book-text-main [overflow-wrap:anywhere]">
                {preview || t("settingsPrompt.assemblyPreviewEmpty")}
              </pre>
            )}
            <p className="border-t border-book-border/35 px-3 py-2 text-caption text-book-text-muted">
              {t("settingsPrompt.assemblyPreviewHint")}
            </p>
          </section>

          <div className="flex min-w-0 flex-col gap-2 sm:flex-row sm:flex-wrap sm:items-center">
            <div className="flex flex-wrap gap-1.5">
              <BookButton variant="secondary" size="sm" onClick={() => addBlock("template")} disabled={!configReady || working || draft.blocks.length >= MAX_PROMPT_ASSEMBLY_BLOCKS || selected.available_templates.length === 0}>
                <Plus size={13} />{t("settingsPrompt.assemblyAddTemplate")}
              </BookButton>
              <BookButton variant="secondary" size="sm" onClick={() => addBlock("variable")} disabled={!configReady || working || draft.blocks.length >= MAX_PROMPT_ASSEMBLY_BLOCKS || (selected.variables.length === 0 && (!projectId || selected.project_context_variables.length === 0))}>
                <Plus size={13} />{t("settingsPrompt.assemblyAddVariable")}
              </BookButton>
              <BookButton variant="secondary" size="sm" onClick={() => addBlock("custom")} disabled={!configReady || working || draft.blocks.length >= MAX_PROMPT_ASSEMBLY_BLOCKS}>
                <Plus size={13} />{t("settingsPrompt.assemblyAddCustom")}
              </BookButton>
            </div>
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
            {draft.blocks.some((block) => !block.value.trim()) ? (
              <span className="min-w-0 text-small text-error sm:flex-1">
                {t("settingsPrompt.assemblyRequiresBlockContent")}
              </span>
            ) : null}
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

const AssemblyBlockRow: React.FC<{
  block: PromptAssemblyBlock;
  index: number;
  count: number;
  summary: PromptAssemblySummary;
  projectContextEnabled: boolean;
  disabled: boolean;
  onChange: (update: Partial<PromptAssemblyBlock>) => void;
  onMove: (offset: -1 | 1) => void;
  onDelete: () => void;
}> = ({ block, index, count, summary, projectContextEnabled, disabled, onChange, onMove, onDelete }) => {
  const { t } = useI18n();
  const kindLabel = t(
    block.kind === "template"
      ? "settingsPrompt.assemblyTemplate"
      : block.kind === "variable"
        ? "settingsPrompt.assemblyVariable"
        : "settingsPrompt.assemblyCustom",
  );
  const variableOptions = projectContextEnabled
    ? [...summary.variables, ...summary.project_context_variables]
    : summary.variables;
  const defaultVariable = variableOptions[0] ?? "";
  return (
    <div className={`grid min-w-0 gap-2 border-b border-book-border/35 py-2 sm:grid-cols-[auto_minmax(9rem,0.55fr)_minmax(0,1fr)_auto] ${block.enabled ? "" : "opacity-60"}`}>
      <label className="flex min-h-9 items-center gap-2 text-small text-book-text-muted">
        <input type="checkbox" checked={block.enabled} disabled={disabled} onChange={(event) => onChange({ enabled: event.target.checked })} aria-label={t("settingsPrompt.assemblyEnabled")} />
        <span>{index + 1}</span>
      </label>
      <label className="grid min-w-0 gap-1 text-small text-book-text-muted">
        <span>{kindLabel}</span>
        <ThemedSelect
          className="pyqt-input min-w-0 w-full"
          value={block.kind}
          aria-label={kindLabel}
          disabled={disabled}
          onChange={(selectedKind) => {
            const kind = selectedKind as PromptAssemblyBlockKind;
            const blockValue = kind === "template"
              ? summary.available_templates[0]?.name ?? ""
              : kind === "variable"
                ? defaultVariable
                : "";
            onChange({ kind, value: blockValue });
          }}
        >
          <option value="template">{t("settingsPrompt.assemblyTemplate")}</option>
          <option value="variable">{t("settingsPrompt.assemblyVariable")}</option>
          <option value="custom">{t("settingsPrompt.assemblyCustom")}</option>
        </ThemedSelect>
      </label>
      {block.kind === "template" ? (
        <ThemedSelect className="pyqt-input min-w-0 w-full self-end" value={block.value} disabled={disabled} onChange={(value) => onChange({ value })} aria-label={t("settingsPrompt.assemblyTemplateSelect")}>
          {summary.available_templates.map((template) => <option key={template.name} value={template.name}>{template.title || template.name}</option>)}
        </ThemedSelect>
      ) : block.kind === "variable" ? (
        <ThemedSelect
          className="pyqt-input min-w-0 w-full self-end"
          value={block.value}
          disabled={disabled}
          onChange={(value) => onChange({ value })}
          aria-label={t("settingsPrompt.assemblyVariableSelect")}
        >
          {summary.variables.map((variable) => (
            <option key={variable} value={variable}>
              {`${t("settingsPrompt.assemblyVariableGroup")}: {{ ${variable} }}`}
            </option>
          ))}
          {projectContextEnabled && summary.project_context_variables.length > 0
            ? summary.project_context_variables.map((variable) => (
                <option key={variable} value={variable}>
                  {`${t("settingsPrompt.projectContextGroup")}: {{ ${variable} }}`}
                </option>
              ))
            : null}
        </ThemedSelect>
      ) : (
        <textarea className="book-control min-h-10 min-w-0 w-full resize-y self-end p-2 font-mono text-small" value={block.value} disabled={disabled} onChange={(event) => onChange({ value: event.target.value })} aria-label={t("settingsPrompt.assemblyCustomPlaceholder")} placeholder={t("settingsPrompt.assemblyCustomPlaceholder")} />
      )}
      <div className="flex shrink-0 items-end gap-1">
        <button type="button" className="a4n-touch-target inline-flex h-9 w-9 items-center justify-center rounded border border-book-border/45 text-book-text-muted disabled:opacity-40" title={t("settingsPrompt.assemblyMoveUp")} aria-label={t("settingsPrompt.assemblyMoveUp")} disabled={disabled || index === 0} onClick={() => onMove(-1)}><ArrowUp size={14} /></button>
        <button type="button" className="a4n-touch-target inline-flex h-9 w-9 items-center justify-center rounded border border-book-border/45 text-book-text-muted disabled:opacity-40" title={t("settingsPrompt.assemblyMoveDown")} aria-label={t("settingsPrompt.assemblyMoveDown")} disabled={disabled || index === count - 1} onClick={() => onMove(1)}><ArrowDown size={14} /></button>
        <button type="button" className="a4n-touch-target inline-flex h-9 w-9 items-center justify-center rounded border border-error/30 text-error disabled:opacity-40" title={t("settingsPrompt.assemblyDelete")} aria-label={t("settingsPrompt.assemblyDelete")} disabled={disabled} onClick={onDelete}><Trash2 size={14} /></button>
      </div>
    </div>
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
      <label className="mt-3 grid min-w-0 gap-1 text-small text-book-text-sub">
        <span>{t("settingsPrompt.outputFieldTarget")}</span>
        <input
          className="pyqt-input min-w-0 w-full"
          value={field.target}
          disabled={disabled}
          onChange={(event) => onChange({ target: event.target.value })}
          placeholder={t("settingsPrompt.outputFieldTargetPlaceholder")}
        />
        <span className="text-caption text-book-text-muted">{t("settingsPrompt.outputFieldTargetHint")}</span>
      </label>
    </article>
  );
};
