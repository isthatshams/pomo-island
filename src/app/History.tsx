import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import {
  type AnswerMap,
  type Checkin,
  type Question,
  type Task,
  answerText,
  api,
  fmtDuration,
  hhmm,
  isEmptyAnswer,
  isVisible,
  minutesBetween,
  useQuestions,
  ymd,
} from "../api";
import { Icon } from "../components/Icon";
import { QuestionForm } from "../components/QuestionForm";
import { useToast, useToolbar } from "./App";
import { TempoRangeReview, TempoReview } from "./Sync";
import { satisfactionOf, summarize, useCheckins } from "./Today";

/** ISO-8601 with the local UTC offset (the DB groups by local date). */
function localIso(d: Date) {
  const off = -d.getTimezoneOffset();
  const p = (n: number) => String(Math.floor(Math.abs(n))).padStart(2, "0");
  return `${ymd(d)}T${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}${off >= 0 ? "+" : "-"}${p(off / 60)}:${p(off % 60)}`;
}
const timeOf = (iso: string) => {
  const d = new Date(iso);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
};

/** `openReview` changes when the end-of-day notice asks to review today. */
export default function History({ openReview = { n: 0 } }: { openReview?: { n: number; day?: string } }) {
  const [day, setDay] = useState(() => new Date());
  const key = ymd(day);
  const [rows] = useCheckins(key, key);
  const [questions] = useQuestions();
  const [tasks, setTasks] = useState<Task[]>([]);
  const [editing, setEditing] = useState<Checkin | null>(null);
  const [reviewing, setReviewing] = useState(false);
  const [customExport, setCustomExport] = useState(false);
  const [rangeSend, setRangeSend] = useState(false);
  useEffect(() => {
    if (!openReview.n) return;
    const [y, m, d] = (openReview.day ?? "").split("-").map(Number);
    setDay(y ? new Date(y, m - 1, d) : new Date());
    setReviewing(true);
  }, [openReview]);
  const [toast, setToast] = useToast();
  const s = useMemo(() => summarize(rows), [rows]);

  useEffect(() => {
    api.listTasks().then(setTasks);
  }, [editing]);

  const shift = (n: number) => setDay((d) => new Date(d.getFullYear(), d.getMonth(), d.getDate() + n));
  const isToday = key === ymd(new Date());

  const daysBefore = (n: number) => ymd(new Date(day.getFullYear(), day.getMonth(), day.getDate() - n));
  const exportRange = async (format: ExportFormat, from: string, to: string) => {
    try {
      const path = await api.exportData(format, from, to);
      setToast(`Exported to Downloads: ${path.split("/").pop()}`);
    } catch (e) {
      setToast(`Export failed: ${e}`);
    }
  };

  const dateLabel = day.toLocaleDateString([], { weekday: "short", day: "numeric", month: "short" });
  useToolbar(
    <>
      <div className="daynav">
        <button className="iconbtn" onClick={() => shift(-1)} aria-label="Previous day" title="Previous day">
          <Icon name="left" size={14} />
        </button>
        <span className="date num">{isToday ? "Today" : dateLabel}</span>
        <button className="iconbtn" onClick={() => shift(1)} disabled={isToday} aria-label="Next day" title="Next day">
          <Icon name="right" size={14} />
        </button>
      </div>
      {!isToday && (
        <button className="btn" onClick={() => setDay(new Date())}>
          Today
        </button>
      )}
      <ToolbarMenu
        label={
          <>
            <Icon name="download" size={13} /> Export
          </>
        }
        items={[
          { label: "This day as CSV", onPick: () => exportRange("csv", key, key) },
          { label: "Last 7 days as CSV", onPick: () => exportRange("csv", daysBefore(6), key) },
          { label: "Last 30 days as CSV", onPick: () => exportRange("csv", daysBefore(29), key) },
          { label: "Last 30 days as JSON", onPick: () => exportRange("json", daysBefore(29), key) },
          { label: "Custom range…", onPick: () => setCustomExport(true) },
        ]}
      />
      <ToolbarMenu
        primary
        label="Send to Tempo"
        items={[
          { label: "This day…", onPick: () => setReviewing(true), disabled: !rows.some((r) => !r.missed) },
          { label: "Custom range…", onPick: () => setRangeSend(true) },
        ]}
      />
    </>,
    [key, isToday, rows],
  );

  return (
    <div className="page">
      {rows.length === 0 ? (
        <div className="empty">
          <strong>No blocks on {isToday ? "this day yet" : dateLabel}</strong>
          Use the arrows in the toolbar to pick another day.
        </div>
      ) : (
        <section className="section">
          <h2 className="section-title">
            {fmtDuration(s.total)} across {s.blocks} {s.blocks === 1 ? "block" : "blocks"}
            {s.missed ? `, ${s.missed} missed` : ""}
          </h2>
          <div className="group">
            {rows.map((c) => {
              const sat = satisfactionOf(c);
              const max = (c.answers.find((a) => a.type === "rating") && questions.find((q) => q.type === "rating")?.options.max) || 5;
              const jk = c.taskTitle?.match(/[A-Z][A-Z0-9]+-\d+/)?.[0];
              return (
                <div key={c.id} className={`row log-row ${c.missed ? "missed" : ""}`}>
                  <div className="when">
                    <span>{hhmm(c.startedAt)}</span>
                    <small>{minutesBetween(c.startedAt, c.endedAt)} min</small>
                  </div>
                  <div className="label">
                    <div className="task">
                      {c.missed ? (
                        "Not filled in"
                      ) : (
                        <>
                          {jk && <span className="jira">{jk}</span>}
                          {jk ? c.taskTitle!.replace(jk, "").replace(/^[\s:–-]+/, "") : (c.taskTitle ?? "No task")}
                        </>
                      )}
                    </div>
                    {c.answers
                      .filter((a) => a.type !== "task" && a.type !== "rating" && !isEmptyAnswer(a.value))
                      .map((a) => (
                        <div key={a.questionId} className="answer">
                          {a.type === "long_text" ? answerText(a.value) : <><b>{a.label}</b> {answerText(a.value)}</>}
                        </div>
                      ))}
                    {sat !== null && (
                      <div className="meter" title={`Satisfaction ${sat} of ${max}`} aria-label={`Satisfaction ${sat} of ${max}`}>
                        {Array.from({ length: max }, (_, i) => (
                          <i key={i} className={i < sat ? "on" : ""} />
                        ))}
                      </div>
                    )}
                  </div>
                  <button className={c.missed ? "btn primary" : "btn"} onClick={() => setEditing(c)}>
                    {c.missed ? "Fill in" : "Edit"}
                  </button>
                </div>
              );
            })}
          </div>
        </section>
      )}

      {editing && (
        <EditSheet
          checkin={editing}
          questions={questions}
          tasks={tasks}
          onClose={() => setEditing(null)}
          onDone={(m) => {
            setEditing(null);
            setToast(m);
          }}
        />
      )}
      {reviewing && (
        <TempoReview
          day={key}
          dateLabel={day.toLocaleDateString([], { weekday: "long", day: "numeric", month: "long" })}
          onClose={() => setReviewing(false)}
          onDone={(m) => {
            setReviewing(false);
            setToast(m);
          }}
        />
      )}
      {rangeSend && (
        <TempoRangeReview
          initialFrom={daysBefore(6)}
          initialTo={key}
          onClose={() => setRangeSend(false)}
          onDone={(m) => {
            setRangeSend(false);
            setToast(m);
          }}
        />
      )}
      {customExport && (
        <ExportSheet
          initialFrom={daysBefore(6)}
          initialTo={key}
          onClose={() => setCustomExport(false)}
          onExport={(f, from, to) => {
            setCustomExport(false);
            exportRange(f, from, to);
          }}
        />
      )}
      {toast}
    </div>
  );
}

type ExportFormat = "csv" | "json";

function ToolbarMenu({ label, items, primary }: {
  label: ReactNode;
  items: { label: string; onPick: () => void; disabled?: boolean }[];
  primary?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const close = (e: MouseEvent) => !ref.current?.contains(e.target as Node) && setOpen(false);
    window.addEventListener("mousedown", close);
    return () => window.removeEventListener("mousedown", close);
  }, [open]);
  return (
    <div className="menu" ref={ref} onKeyDown={(e) => e.key === "Escape" && setOpen(false)}>
      <button className={primary ? "btn primary" : "btn"} onClick={() => setOpen((o) => !o)} aria-expanded={open} aria-haspopup="menu">
        {label}
      </button>
      {open && (
        <div className="menu-pop" role="menu">
          {items.map((i) => (
            <button
              key={i.label}
              role="menuitem"
              disabled={i.disabled}
              onClick={() => {
                setOpen(false);
                i.onPick();
              }}
            >
              {i.label}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

function ExportSheet({ initialFrom, initialTo, onClose, onExport }: {
  initialFrom: string;
  initialTo: string;
  onClose: () => void;
  onExport: (format: ExportFormat, from: string, to: string) => void;
}) {
  const [from, setFrom] = useState(initialFrom);
  const [to, setTo] = useState(initialTo);
  const [format, setFormat] = useState<ExportFormat>("csv");
  const today = ymd(new Date());
  // A half-typed date input reports "". YYYY-MM-DD strings compare in date order.
  const error = !from || !to ? "Pick both dates." : from > to ? "The start date is after the end date." : null;

  return (
    <div className="scrim" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="sheet" role="dialog" aria-modal="true" aria-labelledby="export-sheet-title" onKeyDown={(e) => e.key === "Escape" && onClose()}>
        <h3 id="export-sheet-title">Export a date range</h3>
        <p className="sub">Both days are included. The file is saved to Downloads.</p>
        <form
          className="form"
          onSubmit={(e) => {
            e.preventDefault();
            if (!error) onExport(format, from, to);
          }}
        >
          <div className="q">
            <label htmlFor="export-from">From</label>
            <input id="export-from" className="field num" type="date" max={today} value={from} onChange={(e) => setFrom(e.target.value)} autoFocus />
          </div>
          <div className="q">
            <label htmlFor="export-to">To</label>
            <input id="export-to" className="field num" type="date" max={today} value={to} onChange={(e) => setTo(e.target.value)} />
          </div>
          <div className="q">
            <label>Format</label>
            <div className="seg" role="radiogroup" aria-label="Format">
              {(["csv", "json"] as const).map((f) => (
                <button key={f} type="button" role="radio" aria-checked={format === f} onClick={() => setFormat(f)}>
                  {f.toUpperCase()}
                </button>
              ))}
            </div>
          </div>
          {error && (
            <p className="error-text" role="alert">
              {error}
            </p>
          )}
          <footer>
            <span className="fill" />
            <button type="button" className="btn" onClick={onClose}>
              Cancel
            </button>
            <button type="submit" className="btn primary" disabled={!!error}>
              Export
            </button>
          </footer>
        </form>
      </div>
    </div>
  );
}

function EditSheet({ checkin, questions, tasks, onClose, onDone }: {
  checkin: Checkin;
  questions: Question[];
  tasks: Task[];
  onClose: () => void;
  onDone: (msg: string) => void;
}) {
  const initial = useMemo(() => {
    const m: AnswerMap = {};
    for (const a of checkin.answers) m[a.questionId] = a.type === "task" ? answerText(a.value) : a.value;
    const taskQ = questions.find((q) => q.type === "task");
    if (taskQ && m[taskQ.id] === undefined && checkin.taskTitle) m[taskQ.id] = checkin.taskTitle;
    return m;
  }, [checkin, questions]);
  const [answers, setAnswers] = useState<AnswerMap>(initial);
  const [start, setStart] = useState(timeOf(checkin.startedAt));
  const [end, setEnd] = useState(timeOf(checkin.endedAt));
  const [errors, setErrors] = useState<Set<number>>(new Set());
  const [confirmDelete, setConfirmDelete] = useState(false);

  const save = async () => {
    const visible = questions.filter((q) => isVisible(q, answers));
    const missing = new Set(visible.filter((q) => q.required && isEmptyAnswer(answers[q.id])).map((q) => q.id));
    if (missing.size) return setErrors(missing);
    const base = new Date(checkin.startedAt);
    const at = (hm: string) => {
      const [h, m] = hm.split(":").map(Number);
      return new Date(base.getFullYear(), base.getMonth(), base.getDate(), h, m);
    };
    const s = at(start);
    let e = at(end);
    if (e <= s) e = new Date(e.getTime() + 86_400_000); // crossed midnight
    const payload: AnswerMap = {};
    for (const q of visible) payload[q.id] = answers[q.id] ?? null;
    await api.updateCheckin(checkin.id, localIso(s), localIso(e), payload);
    onDone(checkin.missed ? "Block filled in" : "Block saved");
  };

  return (
    <div className="scrim" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="sheet" role="dialog" aria-modal="true" aria-labelledby="sheet-title" onKeyDown={(e) => e.key === "Escape" && onClose()}>
        <h3 id="sheet-title">{checkin.missed ? "Fill in this block" : "Edit block"}</h3>
        <p className="sub">{new Date(checkin.startedAt).toLocaleDateString([], { weekday: "long", day: "numeric", month: "long" })}</p>
        <div style={{ display: "flex", gap: 8, alignItems: "center", marginBottom: 18 }}>
          <input className="field w-time num" type="time" value={start} onChange={(e) => setStart(e.target.value)} aria-label="Start time" />
          <span className="caption">to</span>
          <input className="field w-time num" type="time" value={end} onChange={(e) => setEnd(e.target.value)} aria-label="End time" />
        </div>
        <QuestionForm
          questions={questions}
          answers={answers}
          onChange={(id, v) => setAnswers((a) => ({ ...a, [id]: v }))}
          tasks={tasks}
          errors={errors}
          onSubmit={save}
          autoFocus
        />
        <footer>
          {confirmDelete ? (
            <button
              className="btn danger"
              onClick={async () => {
                await api.deleteCheckin(checkin.id);
                onDone("Block deleted");
              }}
            >
              Delete block
            </button>
          ) : (
            <button className="btn plain" style={{ color: "var(--red)" }} onClick={() => setConfirmDelete(true)}>
              Delete…
            </button>
          )}
          <span className="fill" />
          <button className="btn" onClick={onClose}>
            Cancel
          </button>
          <button className="btn primary" onClick={save}>
            Save
          </button>
        </footer>
      </div>
    </div>
  );
}
