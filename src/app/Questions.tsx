import { useEffect, useState } from "react";
import { type Condition, type ConditionOp, type Question, type QuestionType, QUESTION_TYPES, api, useQuestions } from "../api";
import { Icon } from "../components/Icon";
import { Field, Q } from "../components/QuestionForm";
import "../island/skin.css";
import { Toggle, useToast } from "./App";

const typeLabel = (t: QuestionType) => QUESTION_TYPES.find((x) => x.value === t)?.label ?? t;

const blank = (): Question => ({
  id: 0,
  label: "",
  type: "short_text",
  required: false,
  options: {},
  condition: null,
  position: 0,
  archived: false,
  version: 1,
});

const OPS: { value: ConditionOp; label: string }[] = [
  { value: "answered", label: "has an answer" },
  { value: "lte", label: "is at most" },
  { value: "gte", label: "is at least" },
  { value: "eq", label: "is" },
  { value: "neq", label: "is not" },
];

export default function Questions() {
  const [qs, reload] = useQuestions(true);
  const [selId, setSelId] = useState<number | null>(null);
  const [draft, setDraft] = useState<Question | null>(null);
  const [dirty, setDirty] = useState(false);
  const [dragId, setDragId] = useState<number | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [preview, setPreview] = useState<unknown>(undefined);
  const [toast, setToast] = useToast();

  useEffect(() => {
    if (selId === null && qs.length && !draft) setSelId(qs[0].id);
  }, [qs, selId, draft]);

  useEffect(() => {
    if (selId === null) return;
    const q = qs.find((x) => x.id === selId);
    if (q) {
      setDraft(structuredClone(q));
      setDirty(false);
      setConfirmDelete(false);
      setPreview(undefined);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selId]);

  const patch = (p: Partial<Question>) => {
    setDraft((d) => (d ? { ...d, ...p } : d));
    setDirty(true);
  };
  const patchOpt = (p: Partial<Question["options"]>) => draft && patch({ options: { ...draft.options, ...p } });

  const save = async () => {
    if (!draft) return;
    try {
      const saved = await api.saveQuestion(draft);
      await reload();
      setSelId(saved.id);
      setDraft(saved);
      setDirty(false);
      setToast(draft.id ? "Question saved" : "Question added");
    } catch (e) {
      setToast(String(e));
    }
  };

  const remove = async () => {
    if (!draft) return;
    if (draft.id) await api.deleteQuestion(draft.id);
    setDraft(null);
    setSelId(null);
    await reload();
    setToast("Question deleted. Past answers are kept.");
  };

  const reorder = async (ids: number[]) => {
    await api.reorderQuestions(ids);
  };
  const drop = (targetId: number) => {
    if (dragId === null || dragId === targetId) return;
    const ids = qs.map((q) => q.id);
    ids.splice(ids.indexOf(targetId), 0, ids.splice(ids.indexOf(dragId), 1)[0]);
    setDragId(null);
    reorder(ids);
  };
  const move = (id: number, dir: -1 | 1) => {
    const ids = qs.map((q) => q.id);
    const i = ids.indexOf(id);
    const j = i + dir;
    if (j < 0 || j >= ids.length) return;
    [ids[i], ids[j]] = [ids[j], ids[i]];
    reorder(ids);
  };

  const others = qs.filter((q) => q.id !== draft?.id);
  const condTarget = draft?.condition ? qs.find((q) => q.id === draft.condition!.questionId) : undefined;

  return (
    <div className="page" style={{ maxWidth: 980 }}>
      <p className="footnote" style={{ margin: "0 0 14px 10px" }}>
        Asked by the island at the end of every focus block. Drag to reorder. Editing a question never changes answers you've already saved.
      </p>
      <div className="qgrid">
        <div className="group" role="listbox" aria-label="Questions" style={{ padding: 2 }}>
          {qs.map((q) => (
            <div
              key={q.id}
              role="option"
              aria-selected={q.id === selId}
              tabIndex={0}
              className={`qrow ${q.archived ? "hidden-q" : ""} ${dragId === q.id ? "dragging" : ""}`}
              draggable
              onDragStart={() => setDragId(q.id)}
              onDragOver={(e) => e.preventDefault()}
              onDrop={() => drop(q.id)}
              onDragEnd={() => setDragId(null)}
              onClick={() => setSelId(q.id)}
              onKeyDown={(e) => {
                if (e.key === "Enter" || e.key === " ") setSelId(q.id);
                if (e.altKey && e.key === "ArrowUp") move(q.id, -1);
                if (e.altKey && e.key === "ArrowDown") move(q.id, 1);
              }}
              title="Drag, or press Option + arrow keys, to reorder"
            >
              <Icon name="grip" size={14} className="grip" />
              <div className="label">
                <span>{q.label}</span>
                <small>
                  {typeLabel(q.type)}
                  {q.archived ? ", hidden" : q.condition ? ", conditional" : q.required ? "" : ", optional"}
                </small>
              </div>
            </div>
          ))}
          <button
            className="addrow"
            onClick={() => {
              setSelId(null);
              setDraft(blank());
              setDirty(true);
              setPreview(undefined);
            }}
          >
            <Icon name="plus" size={13} /> Add question
          </button>
        </div>

        {draft && (
          <div className="inspector">
            <section className="section">
              <div className="group">
                <div className="row">
                  <label className="label" htmlFor="q-label">Question</label>
                  <input id="q-label" className="field" value={draft.label} placeholder="How focused were you?" onChange={(e) => patch({ label: e.target.value })} autoFocus={draft.id === 0} />
                </div>
                <div className="row">
                  <label className="label" htmlFor="q-type">Answer type</label>
                  <select
                    id="q-type"
                    className="field"
                    value={draft.type}
                    onChange={(e) => {
                      const type = e.target.value as QuestionType;
                      const options =
                        type === "rating"
                          ? { min: 1, max: 5, ...draft.options }
                          : type.endsWith("select") && !draft.options.choices
                            ? { ...draft.options, choices: ["First choice", "Second choice"] }
                            : draft.options;
                      patch({ type, options });
                      setPreview(undefined);
                    }}
                  >
                    {QUESTION_TYPES.map((t) => (
                      <option key={t.value} value={t.value}>
                        {t.label}
                      </option>
                    ))}
                  </select>
                </div>
                {["task", "short_text", "long_text", "number", "tags"].includes(draft.type) && (
                  <div className="row">
                    <label className="label" htmlFor="q-ph">Hint text</label>
                    <input id="q-ph" className="field" value={draft.options.placeholder ?? ""} placeholder="Shown inside the empty field" onChange={(e) => patchOpt({ placeholder: e.target.value })} />
                  </div>
                )}
                <div className="row">
                  <div className="label">Required</div>
                  <Toggle checked={draft.required} onChange={(v) => patch({ required: v })} label="Required" />
                </div>
                <div className="row">
                  <div className="label">
                    <span>Ask this question</span>
                    <small>Turn off to hide it without losing its history.</small>
                  </div>
                  <Toggle checked={!draft.archived} onChange={(v) => patch({ archived: !v })} label="Ask this question" />
                </div>
              </div>
            </section>

            {(draft.type === "rating" || draft.type === "number") && (
              <section className="section">
                <h3 className="section-title">Range</h3>
                <div className="group">
                  <div className="row">
                    <label className="label" htmlFor="q-min">Lowest</label>
                    <input id="q-min" className="field w-num num" type="number" value={draft.options.min ?? ""} onChange={(e) => patchOpt({ min: e.target.value === "" ? undefined : Number(e.target.value) })} />
                  </div>
                  <div className="row">
                    <label className="label" htmlFor="q-max">Highest</label>
                    <input id="q-max" className="field w-num num" type="number" value={draft.options.max ?? ""} onChange={(e) => patchOpt({ max: e.target.value === "" ? undefined : Number(e.target.value) })} />
                  </div>
                  {draft.type === "rating" && (
                    <>
                      <div className="row">
                        <label className="label" htmlFor="q-lo">Label for lowest</label>
                        <input id="q-lo" className="field" value={draft.options.lowLabel ?? ""} placeholder="Rough" onChange={(e) => patchOpt({ lowLabel: e.target.value })} />
                      </div>
                      <div className="row">
                        <label className="label" htmlFor="q-hi">Label for highest</label>
                        <input id="q-hi" className="field" value={draft.options.highLabel ?? ""} placeholder="Great" onChange={(e) => patchOpt({ highLabel: e.target.value })} />
                      </div>
                    </>
                  )}
                </div>
              </section>
            )}

            {(draft.type === "single_select" || draft.type === "multi_select") && (
              <section className="section">
                <h3 className="section-title">Choices</h3>
                <div className="group">
                  {(draft.options.choices ?? []).map((c, i) => (
                    <div key={i} className="row">
                      <input
                        className="field"
                        value={c}
                        aria-label={`Choice ${i + 1}`}
                        onChange={(e) => {
                          const choices = [...(draft.options.choices ?? [])];
                          choices[i] = e.target.value;
                          patchOpt({ choices });
                        }}
                      />
                      <button className="iconbtn" aria-label={`Remove choice ${i + 1}`} onClick={() => patchOpt({ choices: (draft.options.choices ?? []).filter((_, j) => j !== i) })}>
                        <Icon name="close" size={11} />
                      </button>
                    </div>
                  ))}
                  <button className="addrow" onClick={() => patchOpt({ choices: [...(draft.options.choices ?? []), ""] })}>
                    <Icon name="plus" size={13} /> Add choice
                  </button>
                </div>
              </section>
            )}

            <section className="section">
              <h3 className="section-title">When to ask</h3>
              <div className="group">
                <div className="row" style={{ flexWrap: "wrap" }}>
                  <select
                    id="q-cond"
                    aria-label="When to ask"
                    className="field"
                    value={draft.condition ? String(draft.condition.questionId) : ""}
                    onChange={(e) => patch({ condition: e.target.value ? ({ questionId: Number(e.target.value), op: "answered" } as Condition) : null })}
                  >
                    <option value="">Every time</option>
                    {others.map((o) => (
                      <option key={o.id} value={o.id}>
                        Only if “{o.label.length > 26 ? o.label.slice(0, 26) + "…" : o.label}”
                      </option>
                    ))}
                  </select>
                  {draft.condition && (
                    <>
                      <select className="field" aria-label="Condition" value={draft.condition.op} onChange={(e) => patch({ condition: { ...draft.condition!, op: e.target.value as ConditionOp } })}>
                        {OPS.map((o) => (
                          <option key={o.value} value={o.value}>
                            {o.label}
                          </option>
                        ))}
                      </select>
                      {draft.condition.op !== "answered" &&
                        (condTarget?.options.choices?.length ? (
                          <select className="field" aria-label="Value" value={String(draft.condition.value ?? "")} onChange={(e) => patch({ condition: { ...draft.condition!, value: e.target.value } })}>
                            <option value="" />
                            {condTarget.options.choices.map((c) => (
                              <option key={c}>{c}</option>
                            ))}
                          </select>
                        ) : (
                          <input
                            className="field w-num num"
                            aria-label="Value"
                            value={String(draft.condition.value ?? "")}
                            onChange={(e) => {
                              const v = e.target.value;
                              patch({ condition: { ...draft.condition!, value: v !== "" && !isNaN(Number(v)) ? Number(v) : v } });
                            }}
                          />
                        ))}
                    </>
                  )}
                </div>
              </div>
            </section>

            <section className="section">
              <h3 className="preview-cap">Preview</h3>
              <div className="isl" style={{ background: "#000", borderRadius: 32, padding: "20px 22px 22px" }}>
                <div className="form">
                  <Q q={draft}>{(id) => <Field id={id} q={draft} value={preview} onChange={setPreview} tasks={[]} />}</Q>
                </div>
              </div>
            </section>

            <footer>
              {confirmDelete ? (
                <button className="btn danger" onClick={remove}>
                  Delete question
                </button>
              ) : (
                <button className="btn plain" style={{ color: "var(--red)" }} onClick={() => setConfirmDelete(true)}>
                  Delete…
                </button>
              )}
              <span className="fill" />
              {dirty && draft.id > 0 && (
                <button
                  className="btn"
                  onClick={() => {
                    const q = qs.find((x) => x.id === draft.id);
                    if (q) setDraft(structuredClone(q));
                    setDirty(false);
                  }}
                >
                  Discard changes
                </button>
              )}
              <button className="btn primary" onClick={save} disabled={!dirty || !draft.label.trim()}>
                {draft.id ? "Save question" : "Add question"}
              </button>
            </footer>
          </div>
        )}
      </div>
      {toast}
    </div>
  );
}
