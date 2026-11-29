import { useId, useMemo, useState } from "react";
import { type AnswerMap, type Question, type Task, isVisible } from "../api";
import { Icon } from "./Icon";

interface Props {
  questions: Question[];
  answers: AnswerMap;
  onChange: (id: number, value: unknown) => void;
  tasks: Task[];
  errors?: Set<number>;
  onSubmit?: () => void;
  autoFocus?: boolean;
}

/** Renders any list of questions. Styled by context: `.isl` (island, dark) or the light main window. */
export function QuestionForm({ questions, answers, onChange, tasks, errors, onSubmit, autoFocus }: Props) {
  const visible = questions.filter((q) => isVisible(q, answers));
  return (
    <div className="form">
      {visible.map((q, i) => (
        <Q key={q.id} q={q} error={errors?.has(q.id)}>
          {(id) => (
            <Field
              id={id}
              q={q}
              value={answers[q.id]}
              onChange={(v) => onChange(q.id, v)}
              tasks={tasks}
              onSubmit={onSubmit}
              autoFocus={autoFocus && i === 0}
            />
          )}
        </Q>
      ))}
    </div>
  );
}

export function Q({ q, error, children }: { q: Question; error?: boolean; children: (id: string) => React.ReactNode }) {
  const id = useId();
  return (
    <div className={`q ${error ? "err" : ""}`}>
      <label htmlFor={id}>
        {q.label || "Untitled question"}
        {!q.required && <span className="req">optional</span>}
      </label>
      {children(id)}
    </div>
  );
}

interface FieldProps {
  id?: string;
  q: Question;
  value: unknown;
  onChange: (v: unknown) => void;
  tasks: Task[];
  onSubmit?: () => void;
  autoFocus?: boolean;
}

function enterSubmits(onSubmit?: () => void, multiline = false) {
  return (e: React.KeyboardEvent) => {
    if (e.key !== "Enter" || e.nativeEvent.isComposing) return;
    if (multiline && e.shiftKey) return; // Shift+Return = new line
    e.preventDefault();
    onSubmit?.();
  };
}

export function Field({ id, q, value, onChange, tasks, onSubmit, autoFocus }: FieldProps) {
  const o = q.options ?? {};
  switch (q.type) {
    case "task":
      return <TaskPicker id={id} value={value} onChange={onChange} tasks={tasks} placeholder={o.placeholder} onSubmit={onSubmit} autoFocus={autoFocus} />;
    case "short_text":
      return (
        <input
          id={id}
          className="field"
          autoFocus={autoFocus}
          value={(value as string) ?? ""}
          placeholder={o.placeholder}
          onChange={(e) => onChange(e.target.value)}
          onKeyDown={enterSubmits(onSubmit)}
        />
      );
    case "long_text":
      return (
        <textarea
          id={id}
          className="field"
          rows={2}
          autoFocus={autoFocus}
          value={(value as string) ?? ""}
          placeholder={o.placeholder}
          onChange={(e) => onChange(e.target.value)}
          onKeyDown={enterSubmits(onSubmit, true)}
        />
      );
    case "number":
      return (
        <input
          id={id}
          className="field"
          type="number"
          style={{ maxWidth: 140 }}
          autoFocus={autoFocus}
          min={o.min}
          max={o.max}
          value={value === undefined || value === null ? "" : String(value)}
          placeholder={o.placeholder}
          onChange={(e) => onChange(e.target.value === "" ? null : Number(e.target.value))}
          onKeyDown={enterSubmits(onSubmit)}
        />
      );
    case "rating": {
      const min = o.min ?? 1;
      const max = Math.min(o.max ?? 5, (o.min ?? 1) + 10);
      const nums = Array.from({ length: Math.max(0, max - min + 1) }, (_, i) => min + i);
      return (
        <div>
          <div className="scale" role="radiogroup" id={id}>
            {nums.map((n) => (
              <button key={n} type="button" role="radio" aria-checked={value === n} onClick={() => onChange(n)}>
                {n}
              </button>
            ))}
          </div>
          {(o.lowLabel || o.highLabel) && (
            <div className="scale-ends">
              <span>{o.lowLabel}</span>
              <span>{o.highLabel}</span>
            </div>
          )}
        </div>
      );
    }
    case "single_select":
    case "yes_no": {
      const choices = q.type === "yes_no" ? ["Yes", "No"] : (o.choices ?? []);
      const current = q.type === "yes_no" ? (value === true ? "Yes" : value === false ? "No" : undefined) : value;
      return (
        <div className="chips" role="radiogroup" id={id}>
          {choices.map((c) => (
            <button
              key={c}
              type="button"
              role="radio"
              className="chip"
              aria-checked={current === c}
              onClick={() => onChange(q.type === "yes_no" ? c === "Yes" : c)}
            >
              {c}
            </button>
          ))}
        </div>
      );
    }
    case "multi_select": {
      const sel = new Set((value as string[]) ?? []);
      return (
        <div className="chips" id={id}>
          {(o.choices ?? []).map((c) => (
            <button
              key={c}
              type="button"
              className="chip"
              aria-pressed={sel.has(c)}
              onClick={() => {
                sel.has(c) ? sel.delete(c) : sel.add(c);
                onChange([...sel]);
              }}
            >
              {c}
            </button>
          ))}
        </div>
      );
    }
    case "tags":
      return <TagInput id={id} value={(value as string[]) ?? []} onChange={onChange} placeholder={o.placeholder} onSubmit={onSubmit} />;
  }
}

function titleOf(v: unknown): string {
  if (typeof v === "string") return v;
  if (v && typeof v === "object" && "title" in v) return String((v as { title: string }).title ?? "");
  return "";
}

function TaskPicker({ id, value, onChange, tasks, placeholder, onSubmit, autoFocus }: {
  id?: string;
  value: unknown;
  onChange: (v: unknown) => void;
  tasks: Task[];
  placeholder?: string;
  onSubmit?: () => void;
  autoFocus?: boolean;
}) {
  const text = titleOf(value);
  const [open, setOpen] = useState(false);
  const [hi, setHi] = useState(0);
  const listId = useId();
  const matches = useMemo(() => {
    const t = text.trim().toLowerCase();
    return tasks.filter((k) => k.title.toLowerCase() !== t && (!t || k.title.toLowerCase().includes(t))).slice(0, 5);
  }, [text, tasks]);
  const showList = open && matches.length > 0;

  return (
    <div>
      <input
        id={id}
        className="field"
        role="combobox"
        aria-expanded={showList}
        aria-controls={listId}
        autoComplete="off"
        autoFocus={autoFocus}
        value={text}
        placeholder={placeholder ?? "What are you working on?"}
        onFocus={(e) => {
          e.currentTarget.select();
          setOpen(true);
        }}
        onBlur={() => setTimeout(() => setOpen(false), 120)}
        onChange={(e) => {
          onChange(e.target.value);
          setOpen(true);
          setHi(0);
        }}
        onKeyDown={(e) => {
          if (showList && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
            e.preventDefault();
            setHi((h) => (h + (e.key === "ArrowDown" ? 1 : -1) + matches.length) % matches.length);
          } else if (e.key === "Tab" && showList && text && !e.shiftKey) {
            onChange(matches[hi].title);
            setOpen(false);
          } else if (e.key === "Enter") {
            e.preventDefault();
            if (showList && text && matches[hi]) {
              onChange(matches[hi].title);
              setOpen(false);
            } else onSubmit?.();
          } else if (e.key === "Escape" && showList) {
            e.stopPropagation();
            setOpen(false);
          }
        }}
      />
      {showList && (
        <ul className="suggest" role="listbox" id={listId}>
          {matches.map((t, i) => (
            <li
              key={t.id}
              role="option"
              aria-selected={i === hi}
              onMouseDown={(e) => {
                e.preventDefault();
                onChange(t.title);
                setOpen(false);
              }}
            >
              {t.jiraKey && <span className="jira">{t.jiraKey}</span>}
              {t.jiraKey ? t.title.replace(t.jiraKey, "").replace(/^[\s:–-]+/, "") : t.title}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function TagInput({ id, value, onChange, placeholder, onSubmit }: {
  id?: string;
  value: string[];
  onChange: (v: unknown) => void;
  placeholder?: string;
  onSubmit?: () => void;
}) {
  const [draft, setDraft] = useState("");
  const add = (raw = draft) => {
    const t = raw.trim().replace(/,$/, "").trim();
    if (t && !value.includes(t)) onChange([...value, t]);
    setDraft("");
  };
  return (
    <div className="field tagbox">
      {value.map((t) => (
        <span key={t} className="tag">
          {t}
          <button type="button" onClick={() => onChange(value.filter((x) => x !== t))} aria-label={`Remove ${t}`}>
            <Icon name="close" size={11} />
          </button>
        </span>
      ))}
      <input
        id={id}
        value={draft}
        placeholder={value.length ? "" : (placeholder ?? "Type, then press comma")}
        onChange={(e) => (e.target.value.endsWith(",") ? add(e.target.value) : setDraft(e.target.value))}
        onBlur={() => add()}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            draft.trim() ? add() : onSubmit?.();
          } else if (e.key === "Backspace" && !draft && value.length) {
            onChange(value.slice(0, -1));
          }
        }}
      />
    </div>
  );
}
