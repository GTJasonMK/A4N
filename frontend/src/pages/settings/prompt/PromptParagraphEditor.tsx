import React, { useEffect, useRef, useState } from "react";
import { ArrowDown, ArrowUp, Plus, Trash2 } from "lucide-react";
import { BookButton, BookIconButton } from "../../../components/ui/BookButton";
import { useI18n } from "../../../i18n";
import { joinPromptParagraphs, splitPromptParagraphs, type PromptParagraph } from "./paragraphs";

export const PromptParagraphEditor: React.FC<{
  value: string;
  disabled: boolean;
  onChange: (content: string) => void;
}> = ({ value, disabled, onChange }) => {
  const { t } = useI18n();
  const [paragraphs, setParagraphs] = useState(() => splitPromptParagraphs(value));
  const currentValue = useRef(value);
  const controls = useRef(new Map<string, HTMLTextAreaElement>());
  useEffect(() => {
    if (value === currentValue.current) return;
    currentValue.current = value;
    setParagraphs(splitPromptParagraphs(value));
  }, [value]);
  const change = (next: PromptParagraph[]) => {
    setParagraphs(next);
    const content = joinPromptParagraphs(next);
    currentValue.current = content;
    onChange(content);
  };
  const focus = (id: string) => requestAnimationFrame(() => controls.current.get(id)?.focus());
  const move = (index: number, offset: number) => {
    const next = [...paragraphs];
    [next[index], next[index + offset]] = [next[index + offset], next[index]];
    change(next);
    focus(paragraphs[index].id);
  };
  return <div className="grid min-w-0 gap-5" data-prompt-paragraphs>
    {paragraphs.map((paragraph, index) => <section key={paragraph.id} className="min-w-0" data-prompt-paragraph>
      <div className="mb-1 flex min-w-0 items-center justify-between gap-2">
        <label htmlFor={`prompt-paragraph-${paragraph.id}`} className="text-small font-medium text-book-text-sub">{t("settingsPrompt.paragraphNumber", { number: index + 1 })}</label>
        <div className="flex shrink-0 gap-1">
          <BookIconButton label={t("settingsPrompt.moveParagraphUp", { number: index + 1 })} disabled={disabled || index === 0} onClick={() => move(index, -1)}><ArrowUp size={15} aria-hidden="true" /></BookIconButton>
          <BookIconButton label={t("settingsPrompt.moveParagraphDown", { number: index + 1 })} disabled={disabled || index === paragraphs.length - 1} onClick={() => move(index, 1)}><ArrowDown size={15} aria-hidden="true" /></BookIconButton>
          <BookIconButton className="text-error" label={t("settingsPrompt.deleteParagraph", { number: index + 1 })} disabled={disabled} onClick={() => {
            const next = paragraphs.filter((item) => item.id !== paragraph.id);
            if (!next.length) next.push({ id: crypto.randomUUID(), text: "", separator: "" });
            change(next); focus(next[Math.min(index, next.length - 1)].id);
          }}><Trash2 size={15} aria-hidden="true" /></BookIconButton>
        </div>
      </div>
      <textarea id={`prompt-paragraph-${paragraph.id}`} ref={(element) => {
        if (element) controls.current.set(paragraph.id, element); else controls.current.delete(paragraph.id);
      }} className="pyqt-input min-h-28 min-w-0 w-full resize-y text-sm leading-relaxed" rows={Math.min(16, Math.max(4, paragraph.text.split("\n").length + 1))}
        value={paragraph.text} disabled={disabled} spellCheck={false} placeholder={t("settingsPrompt.paragraphPlaceholder")}
        onChange={(event) => change(paragraphs.map((item) => item.id === paragraph.id ? { ...item, text: event.target.value } : item))} />
    </section>)}
    <BookButton variant="secondary" className="justify-self-start" disabled={disabled} onClick={() => {
      const paragraph = { id: crypto.randomUUID(), text: "", separator: "" };
      change([...paragraphs, paragraph]); focus(paragraph.id);
    }}><Plus size={15} aria-hidden="true" />{t("settingsPrompt.addParagraph")}</BookButton>
  </div>;
};
