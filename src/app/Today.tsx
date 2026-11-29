import { useEffect, useMemo, useState } from "react";
import { type Checkin, answerText, api, fmtDuration, hhmm, minutesBetween, useEvent, useSettings, ymd } from "../api";
import { TASK_COLORS } from "./App";

export function useCheckins(from: string, to: string) {
  const [rows, setRows] = useState<Checkin[]>([]);
  const reload = () => api.listCheckins(from, to).then(setRows);
  useEffect(() => {
    reload();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [from, to]);
  useEvent("checkins:changed", reload, [from, to]);
  return [rows, reload] as const;
}

export function satisfactionOf(c: Checkin): number | null {
  const a = c.answers.find((x) => x.type === "rating");
  return typeof a?.value === "number" ? a.value : null;
}

export function summarize(rows: Checkin[]) {
  const answered = rows.filter((r) => !r.missed);
  const total = answered.reduce((s, r) => s + minutesBetween(r.startedAt, r.endedAt), 0);
  const sats = answered.map(satisfactionOf).filter((x): x is number => x !== null);
  const avg = sats.length ? sats.reduce((a, b) => a + b, 0) / sats.length : null;
  const byTask = new Map<string, { mins: number; sats: number[] }>();
  for (const r of answered) {
    const k = r.taskTitle ?? "No task";
    const t = byTask.get(k) ?? { mins: 0, sats: [] };
    t.mins += minutesBetween(r.startedAt, r.endedAt);
    const s = satisfactionOf(r);
    if (s !== null) t.sats.push(s);
    byTask.set(k, t);
  }
  return {
    total,
    blocks: answered.length,
    missed: rows.length - answered.length,
    avg,
    byTask: [...byTask.entries()].sort((a, b) => b[1].mins - a[1].mins),
  };
}

/** Assigns colours in order of first appearance so a task keeps its colour all day. */
function colorMap(rows: Checkin[]) {
  const m = new Map<string, string>();
  for (const r of rows) {
    const k = r.taskTitle ?? "No task";
    if (!m.has(k)) m.set(k, TASK_COLORS[m.size % TASK_COLORS.length]);
  }
  return m;
}

const toMin = (hm: string) => {
  const [h, m] = hm.split(":").map(Number);
  return h * 60 + (m || 0);
};
const minOfDay = (iso: string) => {
  const d = new Date(iso);
  return d.getHours() * 60 + d.getMinutes();
};

export default function Today() {
  const [settings] = useSettings();
  const today = ymd(new Date());
  const [rows] = useCheckins(today, today);
  const s = useMemo(() => summarize(rows), [rows]);
  const colors = useMemo(() => colorMap(rows), [rows]);
  const [now, setNow] = useState(() => new Date());
  useEffect(() => {
    const id = setInterval(() => setNow(new Date()), 60_000);
    return () => clearInterval(id);
  }, []);

  // Hours shown: working hours, stretched to include anything logged outside them.
  const nowMin = now.getHours() * 60 + now.getMinutes();
  let start = toMin(settings?.workStart ?? "09:00");
  let end = toMin(settings?.workEnd ?? "17:00");
  if (end <= start) end = start + 8 * 60;
  for (const r of rows) {
    start = Math.min(start, minOfDay(r.startedAt));
    end = Math.max(end, minOfDay(r.endedAt));
  }
  const h0 = Math.floor(start / 60);
  const h1 = Math.max(h0 + 1, Math.ceil(end / 60));
  const hours = Array.from({ length: h1 - h0 }, (_, i) => h0 + i);

  // Minutes per hour per task (a block that spans an hour boundary is split).
  const perHour = hours.map((h) => {
    const segs = new Map<string, number>();
    let missed = 0;
    for (const r of rows) {
      const a = Math.max(minOfDay(r.startedAt), h * 60);
      const b = Math.min(Math.max(minOfDay(r.endedAt), minOfDay(r.startedAt) + 1), h * 60 + 60);
      if (b <= a) continue;
      if (r.missed) missed += b - a;
      else {
        const k = r.taskTitle ?? "No task";
        segs.set(k, (segs.get(k) ?? 0) + b - a);
      }
    }
    return { h, segs: [...segs.entries()], missed };
  });

  const notes = rows
    .filter((r) => !r.missed)
    .map((r) => ({
      id: r.id,
      at: r.startedAt,
      text: r.answers
        .filter((a) => a.type === "long_text" || a.type === "short_text")
        .map((a) => answerText(a.value))
        .filter(Boolean)
        .join("\n"),
    }))
    .filter((n) => n.text);

  const caption = [
    `${s.blocks} ${s.blocks === 1 ? "block" : "blocks"}`,
    s.avg !== null ? `satisfaction ${s.avg.toFixed(1)}` : "",
    s.missed ? `${s.missed} to fill in` : "",
  ]
    .filter(Boolean)
    .join(", ");
  const colW = 100 / hours.length;
  const xOf = (min: number) => `${((min - h0 * 60) / ((h1 - h0) * 60)) * 100}%`;

  return (
    <div className="page">
      <section className="section">
        <div className="group summary">
          <div className="caption">{now.toLocaleDateString([], { weekday: "long", day: "numeric", month: "long" })}</div>
          <div className="big">{fmtDuration(s.total)}</div>
          <div className="caption">{s.blocks === 0 ? "Your first check-in comes at the end of this focus block." : caption}</div>

          <div className="chart" role="img" aria-label={`Focus time per hour from ${fmtHour(h0 * 60)} to ${fmtHour(h1 * 60)}`}>
            {[60, 30].map((m) => (
              <div key={m} className="grid" style={{ bottom: `${(m / 60) * 100}%` }}>
                <span>{m}m</span>
              </div>
            ))}
            <div className="base" />
            {perHour.map(({ h, segs, missed }, i) => (
              <div
                key={h}
                className="col"
                style={{ left: `calc(${i * colW}% + 3px)`, width: `calc(${colW}% - 6px)` }}
                title={`${fmtHour(h * 60)}: ${segs.reduce((a, [, m]) => a + m, 0)} min`}
              >
                {segs.map(([k, m]) => (
                  <i key={k} style={{ height: `${(m / 60) * 132}px`, background: colors.get(k) }} />
                ))}
                {missed > 0 && <i className="missed" style={{ height: `${(missed / 60) * 132}px` }} />}
              </div>
            ))}
            {nowMin >= h0 * 60 && nowMin <= h1 * 60 && <span className="nowline" style={{ left: xOf(nowMin) }} />}
          </div>
          <div className="axis" aria-hidden="true">
            {hours.filter((_, i) => hours.length <= 10 || i % 2 === 0).map((h) => (
              <span key={h} style={{ left: `${((h - h0 + 0.5) / hours.length) * 100}%` }}>
                {String(h % 24).padStart(2, "0")}
              </span>
            ))}
          </div>
          {s.byTask.length > 0 && (
            <div className="legend">
              {s.byTask.map(([name]) => (
                <span key={name}>
                  <i style={{ background: colors.get(name) }} />
                  {name}
                </span>
              ))}
            </div>
          )}
        </div>
      </section>

      {s.byTask.length > 0 && (
        <section className="section">
          <h2 className="section-title">Tasks</h2>
          <div className="group">
            {s.byTask.map(([name, t]) => (
              <div key={name} className="row task-row">
                <span className="swatch-dot" style={{ background: colors.get(name) }} />
                <span className="name">{name}</span>
                <span className="bar">
                  <i style={{ width: `${(t.mins / s.byTask[0][1].mins) * 100}%`, background: colors.get(name) }} />
                </span>
                <span className="dur">{fmtDuration(t.mins)}</span>
              </div>
            ))}
          </div>
        </section>
      )}

      {notes.length > 0 && (
        <section className="section">
          <h2 className="section-title">Notes</h2>
          <div className="group">
            {notes.map((n) => (
              <div key={n.id} className="row note-row">
                <time>{hhmm(n.at)}</time>
                <span className="text">{n.text}</span>
              </div>
            ))}
          </div>
        </section>
      )}
    </div>
  );
}

function fmtHour(min: number) {
  const h = Math.floor(min / 60) % 24;
  return `${String(h).padStart(2, "0")}:00`;
}
