import React, { useState } from "react";
import { LockKeyhole } from "lucide-react";
import type { PromptOutputDefinition } from "../../../api/generated/host";
import { useI18n, type MessageKey } from "../../../i18n";
import { objectSchema } from "./structuredOutput";

const labels: Record<string, MessageKey> = {
  title: "settingsPrompt.outputMeanings.title", summary: "settingsPrompt.outputMeanings.summary",
  scene_summary: "settingsPrompt.outputMeanings.scene_summary", frames: "settingsPrompt.outputMeanings.frames",
  frame_prompt: "settingsPrompt.outputMeanings.frame_prompt", negative_prompt: "settingsPrompt.outputMeanings.negative_prompt",
  blocking_state: "settingsPrompt.outputMeanings.blocking_state", lighting_state: "settingsPrompt.outputMeanings.lighting_state",
  visual_prompt: "settingsPrompt.outputMeanings.visual_prompt", motion_prompt: "settingsPrompt.outputMeanings.motion_prompt",
  shots: "settingsPrompt.outputMeanings.shots", segments: "settingsPrompt.outputMeanings.segments",
  chapters: "settingsPrompt.outputMeanings.chapters", characters: "settingsPrompt.outputMeanings.characters",
  world_setting: "settingsPrompt.outputMeanings.world_setting", relationships: "settingsPrompt.outputMeanings.relationships",
  theme: "settingsPrompt.outputMeanings.theme", key_events: "settingsPrompt.outputMeanings.key_events",
  character_focus: "settingsPrompt.outputMeanings.character_focus", dialogue_cues: "settingsPrompt.outputMeanings.dialogue_cues",
  name: "settingsPrompt.outputMeanings.name", description: "settingsPrompt.outputMeanings.description",
  blueprint_story_core: "settingsPrompt.outputMeanings.blueprint_story_core",
  blueprint_world: "settingsPrompt.outputMeanings.world_setting",
  blueprint_characters: "settingsPrompt.outputMeanings.characters",
  blueprint_relationships: "settingsPrompt.outputMeanings.relationships",
};

type Props = {
  definitions: PromptOutputDefinition[];
  disabled: boolean;
  onDescriptionChange: (index: number, path: string[], description: string) => void;
};

export const RequiredOutputFields: React.FC<Props> = ({ definitions, disabled, onDescriptionChange }) => {
  const { t } = useI18n();
  const [expanded, setExpanded] = useState<Set<string>>(() => new Set());
  const fieldName = (name: string) => labels[name] ? t(labels[name]) : name;
  const render = (raw: unknown, root: unknown, index: number, path: string[], depth = 0): React.ReactNode => {
    if (depth > 8) return null;
    let schema = objectSchema(raw);
    let resolvedPath = path;
    if (typeof schema.$ref === "string" && schema.$ref.startsWith("#/")) {
      resolvedPath = schema.$ref.slice(2).split("/").map((part) => part.replace(/~1/g, "/").replace(/~0/g, "~"));
      schema = objectSchema(resolvedPath.reduce<unknown>((value, part) => objectSchema(value)[part], root));
    }
    if (schema.items) return render(schema.items, root, index, [...resolvedPath, "items"], depth + 1);
    const properties = objectSchema(schema.properties);
    const required = Array.isArray(schema.required) ? schema.required : [];
    return <div className="grid min-w-0 divide-y divide-book-border/30">
      {Object.entries(properties).map(([name, rawProperty]) => {
        const property = objectSchema(rawProperty);
        const propertyPath = [...resolvedPath, "properties", name];
        const key = JSON.stringify([index, propertyPath]);
        const hasChildren = Boolean(property.properties || property.items || property.$ref);
        return <div key={name} className="min-w-0 py-2.5">
          <div className="flex min-w-0 flex-wrap items-baseline gap-x-2 gap-y-1">
            <span className="break-words text-small font-medium text-book-text-main">{fieldName(name)}</span>
            {labels[name] && <code className="break-all text-caption text-book-text-muted">{name}</code>}
            <span className="ml-auto text-caption text-book-text-muted">{t(required.includes(name) ? "settingsPrompt.systemRequiredField" : "settingsPrompt.systemOptionalField")}</span>
          </div>
          <label className="mt-1 grid min-w-0 gap-1 text-caption text-book-text-muted">
            <span>{t("settingsPrompt.fieldWritingGuide", { name: fieldName(name) })}</span>
            <textarea className="pyqt-input min-h-14 w-full resize-y text-small" value={typeof property.description === "string" ? property.description : ""}
              disabled={disabled} placeholder={t("settingsPrompt.requiredFieldDescriptionPlaceholder")}
              onChange={(event) => onDescriptionChange(index, propertyPath, event.target.value)} />
          </label>
          {hasChildren && <details className="mt-1 min-w-0" onToggle={(event) => {
            const open = event.currentTarget.open;
            setExpanded((current) => {
              if (current.has(key) === open) return current;
              const next = new Set(current);
              if (open) next.add(key); else next.delete(key);
              return next;
            });
          }}>
            <summary className="cursor-pointer text-small text-book-text-sub">{t("settingsPrompt.showNestedFields")}</summary>
            {expanded.has(key) && <div className="mt-1 min-w-0 border-l border-book-border/40 pl-3">{render(property, root, index, propertyPath, depth + 1)}</div>}
          </details>}
        </div>;
      })}
    </div>;
  };
  return <section className="min-w-0 border-b border-book-border/40 p-3" aria-label={t("settingsPrompt.requiredOutputs")}>
    <h5 className="flex items-center gap-2 text-small font-semibold text-book-text-main"><LockKeyhole size={14} aria-hidden="true" />{t("settingsPrompt.requiredOutputs")}</h5>
    <p className="mt-1 text-caption text-book-text-muted">{t("settingsPrompt.requiredOutputsHint")}</p>
    {definitions.length === 0 ? <p className="mt-2 text-small text-book-text-muted">{t("settingsPrompt.runtimeOutputFields")}</p> : definitions.map((definition, index) => <div key={definition.name}>
      {definitions.length > 1 && <h6 className="mt-3 text-small font-semibold text-book-text-main">{fieldName(definition.name)}</h6>}
      {render(definition.schema, definition.schema, index, [])}
    </div>)}
  </section>;
};
