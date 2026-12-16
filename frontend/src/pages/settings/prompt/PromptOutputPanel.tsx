import type { PromptDefinition, PromptOutputDefinition } from "../../../api/generated/host";
import { BookTextarea } from "../../../components/ui/BookInput";
import { useI18n } from "../../../i18n";
import { isJsonRecord } from "../../../utils/jsonRecord";

export function PromptOutputPanel({ definition, outputs }: { definition: PromptDefinition; outputs: PromptOutputDefinition[] }) {
  const { t } = useI18n();
  return <section className="flex min-w-0 flex-wrap items-baseline gap-x-3 gap-y-2 border-b border-book-border/40 pb-3 text-small" data-prompt-output>
    <h4 className="shrink-0 font-semibold text-book-text-main">{t("settingsPrompt.outputFormat")}</h4>
    {outputs.length > 1 && <p className="basis-full text-book-text-sub">{t("settingsPrompt.agentOutputFormat")}</p>}
    {definition.request_kind !== "chat" ? <p className="min-w-0 flex-1 text-book-text-sub">{t(definition.request_kind === "component"
      ? "settingsPrompt.componentOutput" : "settingsPrompt.mediaPromptOutput")}</p> : outputs.map((output) => {
      if (output.format === "text") return <p key={output.name} className="min-w-0 flex-1 text-book-text-sub">{t("settingsPrompt.plainTextOutput")}</p>;
      if (output.format === "tool_calls") return outputs.length > 1 ? null : <p key={output.name} className="min-w-0 flex-1 text-book-text-sub">{t("settingsPrompt.nativeToolOutput")}</p>;
      const schema = definition.output_contract?.schema ?? output.schema;
      const fields = isJsonRecord(schema) && isJsonRecord(schema.properties) ? Object.keys(schema.properties) : [];
      return <div key={output.name} className="grid min-w-0 basis-full gap-2" data-prompt-output-json>
        {outputs.length === 1 && <>
          <p className="break-words text-book-text-sub">{t(definition.output_contract ? "settingsPrompt.customOutputFormat"
            : isJsonRecord(schema) && schema.type === "array" ? "settingsPrompt.jsonArrayOutput" : "settingsPrompt.jsonObjectOutput")}</p>
          {fields.length > 0 && <p className="break-words font-mono text-caption text-book-text-muted">{fields.join("、")}</p>}
        </>}
        <details className="min-w-0">
          <summary className="w-fit cursor-pointer text-book-text-muted">{t(outputs.length > 1 ? "settingsPrompt.jsonProtocol" : "settingsPrompt.viewOutputFields")}</summary>
          <BookTextarea label={t("settingsPrompt.modelOutputSchema")} readOnly value={JSON.stringify(schema, null, 2)} rows={14}
            className="mt-2 resize-y font-mono text-small" data-prompt-output-schema />
          {definition.output_contract && <BookTextarea label={t("settingsPrompt.outputProjection")} readOnly
            value={JSON.stringify(definition.output_contract.projection, null, 2)} rows={8} className="mt-2 resize-y font-mono text-small" />}
        </details>
      </div>;
    })}
  </section>;
}
