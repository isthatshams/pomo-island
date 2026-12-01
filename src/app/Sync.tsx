import { useEffect, useMemo, useState } from "react";
import { Toggle } from "./App";
import { type IntegrationStatus, type SyncEntry, api, fmtDuration, useIntegration, ymd } from "../api";

const DEFAULT_JQL = "assignee = currentUser() AND statusCategory != Done ORDER BY updated DESC";

const errText = (e: unknown) => String(e).replace(/^Error:\s*/, "");

/** Settings → Timesheet sync. */
export function SyncSection({ toast }: { toast: (m: string) => void }) {
  const [s] = useIntegration();
  const [sheet, setSheet] = useState<"jira" | "tempo" | null>(null);
  const [busy, setBusy] = useState(false);
  if (!s) return null;

  const refresh = async () => {
    setBusy(true);
    try {
      const n = await api.jiraRefresh();
      toast(`${n.issueCount} Jira ${n.issueCount === 1 ? "issue" : "issues"} in the task picker`);
    } catch (e) {
      toast(errText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="section">
      <h2 className="section-title">Timesheet sync</h2>
      <div className="group">
        <div className="row">
          <div className="label">
            <span>Jira</span>
            <small>
              {s.jiraConnected
                ? `${s.displayName || s.jiraEmail} on ${s.jiraSite}. ${s.issueCount} ${s.issueCount === 1 ? "issue" : "issues"} in the task picker.`
                : `${s.jiraSite}. Puts your open issues in the task picker.`}
            </small>
          </div>
          {s.jiraConnected ? (
            <>
              <button className="btn" onClick={refresh} disabled={busy}>
                {busy ? "Refreshing…" : "Refresh issues"}
              </button>
              <button className="btn" onClick={() => setSheet("jira")}>
                Edit…
              </button>
            </>
          ) : (
            <button className="btn" onClick={() => setSheet("jira")}>
              Connect…
            </button>
          )}
        </div>
        <div className="row">
          <div className="label">
            <span>Tempo</span>
            <small>
              {s.tempoConnected
                ? "Connected. Send a day's blocks from History."
                : s.jiraConnected
                  ? "At the end of the day you review your blocks, then each task becomes a Tempo worklog with your notes."
                  : "Connect Jira first. Tempo logs time against your Jira account."}
            </small>
          </div>
          {s.tempoConnected ? (
            <button
              className="btn"
              onClick={async () => {
                await api.disconnect("tempo");
                toast("Tempo disconnected");
              }}
            >
              Disconnect
            </button>
          ) : (
            <button className="btn" onClick={() => setSheet("tempo")} disabled={!s.jiraConnected}>
              Connect…
            </button>
          )}
        </div>
        {s.tempoConnected && (
          <div className="row">
            <div className="label">
              <span>Send automatically</span>
              <small>
                After working hours, each day's blocks go to Tempo without the review. Edits you make later in History are sent on the
                next pass, and the island tells you if anything fails.
              </small>
            </div>
            <Toggle
              checked={s.autoSend}
              label="Send to Tempo automatically"
              onChange={async (v) => {
                try {
                  await api.setAutoSend(v);
                } catch (e) {
                  toast(errText(e));
                }
              }}
            />
          </div>
        )}
      </div>
      <p className="footnote">API tokens are stored in your Mac's Keychain, not in the app's database.</p>

      {sheet === "jira" && (
        <JiraSheet
          status={s}
          onClose={() => setSheet(null)}
          onDone={(m) => {
            setSheet(null);
            toast(m);
          }}
        />
      )}
      {sheet === "tempo" && (
        <TempoSheet
          onClose={() => setSheet(null)}
          onDone={(m) => {
            setSheet(null);
            toast(m);
          }}
        />
      )}
    </section>
  );
}

function Sheet({ title, sub, children, onClose }: { title: string; sub?: React.ReactNode; children: React.ReactNode; onClose: () => void }) {
  return (
    <div className="scrim" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="sheet" role="dialog" aria-modal="true" aria-labelledby="sync-sheet-title" onKeyDown={(e) => e.key === "Escape" && onClose()}>
        <h3 id="sync-sheet-title">{title}</h3>
        {sub && <p className="sub">{sub}</p>}
        {children}
      </div>
    </div>
  );
}

function JiraSheet({ status, onClose, onDone }: { status: IntegrationStatus; onClose: () => void; onDone: (m: string) => void }) {
  const [site, setSite] = useState(status.jiraSite);
  const [email, setEmail] = useState(status.jiraEmail);
  const [token, setToken] = useState("");
  const [jql, setJql] = useState(status.jql || DEFAULT_JQL);
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const connect = async () => {
    setBusy(true);
    setErr(null);
    try {
      const s = await api.jiraConnect(site, email, token, jql);
      onDone(`Connected to Jira. ${s.issueCount} ${s.issueCount === 1 ? "issue" : "issues"} in the task picker.`);
    } catch (e) {
      setErr(errText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Sheet title={status.jiraConnected ? "Jira connection" : "Connect Jira"} sub="Your open issues show up in the task picker, and worklogs are filed against them." onClose={onClose}>
      <form
        className="form"
        onSubmit={(e) => {
          e.preventDefault();
          connect();
        }}
      >
        <div className="q">
          <label htmlFor="jira-site">Site</label>
          <input id="jira-site" className="field" value={site} onChange={(e) => setSite(e.target.value)} placeholder="yourcompany.atlassian.net" autoComplete="off" />
        </div>
        <div className="q">
          <label htmlFor="jira-email">Email</label>
          <input id="jira-email" className="field" type="email" value={email} onChange={(e) => setEmail(e.target.value)} placeholder="The address you sign in to Jira with" autoComplete="off" autoFocus={!email} />
        </div>
        <div className="q">
          <label htmlFor="jira-token">API token</label>
          <input
            id="jira-token"
            className="field"
            type="password"
            value={token}
            onChange={(e) => setToken(e.target.value)}
            placeholder={status.jiraConnected ? "Paste a new token to replace the saved one" : "Paste your token"}
            autoComplete="off"
            autoFocus={!!email}
          />
          <p className="hint">
            Create one in your Atlassian account under Security, API tokens.{" "}
            <button type="button" className="btn plain inline" onClick={() => api.openLink("jira-token")}>
              Open API tokens
            </button>
          </p>
        </div>
        <div className="q">
          <label htmlFor="jira-jql">Issues to show</label>
          <textarea id="jira-jql" className="field mono-ish" rows={2} value={jql} onChange={(e) => setJql(e.target.value)} spellCheck={false} />
          <p className="hint">A JQL search. The default is your unresolved issues.</p>
        </div>
        {err && (
          <p className="error-text" role="alert">
            {err}
          </p>
        )}
        <footer className="sheet-foot">
          {status.jiraConnected && (
            <button
              type="button"
              className="btn plain"
              style={{ color: "var(--red)" }}
              onClick={async () => {
                await api.disconnect("jira");
                onDone("Jira disconnected");
              }}
            >
              Disconnect
            </button>
          )}
          <span className="fill" />
          <button type="button" className="btn" onClick={onClose}>
            Cancel
          </button>
          <button className="btn primary" disabled={busy || !token.trim()}>
            {busy ? "Connecting…" : status.jiraConnected ? "Save" : "Connect"}
          </button>
        </footer>
      </form>
    </Sheet>
  );
}

function TempoSheet({ onClose, onDone }: { onClose: () => void; onDone: (m: string) => void }) {
  const [token, setToken] = useState("");
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const connect = async () => {
    setBusy(true);
    setErr(null);
    try {
      await api.tempoConnect(token);
      onDone("Connected to Tempo");
    } catch (e) {
      setErr(errText(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Sheet title="Connect Tempo" sub="Lets Pomo Island create and update worklogs in your Tempo timesheet." onClose={onClose}>
      <form
        className="form"
        onSubmit={(e) => {
          e.preventDefault();
          connect();
        }}
      >
        <div className="q">
          <label htmlFor="tempo-token">API token</label>
          <input id="tempo-token" className="field" type="password" value={token} onChange={(e) => setToken(e.target.value)} placeholder="Paste your token" autoComplete="off" autoFocus />
          <p className="hint">
            In Tempo, go to Settings, then API integration, and create a token with access to worklogs.{" "}
            <button type="button" className="btn plain inline" onClick={() => api.openLink("tempo-token")}>
              Open Tempo settings
            </button>
          </p>
        </div>
        {err && (
          <p className="error-text" role="alert">
            {err}
          </p>
        )}
        <footer className="sheet-foot">
          <span className="fill" />
          <button type="button" className="btn" onClick={onClose}>
            Cancel
          </button>
          <button className="btn primary" disabled={busy || !token.trim()}>
            {busy ? "Checking…" : "Connect"}
          </button>
        </footer>
      </form>
    </Sheet>
  );
}

// ---------- History → Send to Tempo ----------

const STATUS_TEXT: Record<SyncEntry["status"], string> = {
  new: "Not sent",
  synced: "Sent",
  changed: "Changed since it was sent",
  noIssue: "No Jira key",
  removed: "No blocks left. Will be deleted from Tempo.",
};

const clock = (hms: string) => hms.slice(0, 5);

export function TempoReview({ day, dateLabel, onClose, onDone }: { day: string; dateLabel: string; onClose: () => void; onDone: (m: string) => void }) {
  const [status] = useIntegration();
  const [entries, setEntries] = useState<SyncEntry[] | null>(null);
  const [picked, setPicked] = useState<Set<number>>(new Set());
  const [notes, setNotes] = useState<Record<number, string>>({});
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState<{ title: string; error: string }[]>([]);
  const [err, setErr] = useState<string | null>(null);

  const load = () =>
    api.syncPreview(day).then((es) => {
      setEntries(es);
      setPicked(new Set(es.filter((e) => e.status === "new" || e.status === "changed" || e.status === "removed").map((e) => e.taskId)));
      setNotes(Object.fromEntries(es.map((e) => [e.taskId, e.description])));
    });
  useEffect(() => {
    load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [day]);

  const total = useMemo(() => (entries ?? []).filter((e) => e.status !== "removed").reduce((s, e) => s + e.seconds, 0), [entries]);
  const ready = status?.jiraConnected && status.tempoConnected;

  if (status && !ready) return <ConnectFirst status={status} sub={dateLabel} onClose={onClose} />;

  const send = async () => {
    if (!entries) return;
    setBusy(true);
    setErr(null);
    try {
      const r = await api.syncPush(
        day,
        entries.filter((e) => picked.has(e.taskId)).map((e) => ({ taskId: e.taskId, description: notes[e.taskId] })),
      );
      const parts = [
        r.created && `sent ${r.created} ${r.created === 1 ? "worklog" : "worklogs"}`,
        r.updated && `updated ${r.updated}`,
        r.deleted && `deleted ${r.deleted}`,
      ].filter(Boolean) as string[];
      const summary = parts.length ? parts.join(", ") : "nothing new to send";
      if (r.failed.length) {
        setFailed(r.failed);
        await load();
        if (parts.length) setErr(`Tempo: ${summary}. ${r.failed.length} could not be sent.`);
      } else {
        onDone(`Tempo: ${summary[0].toUpperCase()}${summary.slice(1)}`);
      }
    } catch (e) {
      setErr(errText(e));
    } finally {
      setBusy(false);
    }
  };

  const count = entries?.filter((e) => picked.has(e.taskId)).length ?? 0;

  return (
    <Sheet
      title="Send to Tempo"
      sub={entries ? `${dateLabel}. ${fmtDuration(Math.round(total / 60))} in ${entries.filter((e) => e.status !== "removed").length} tasks.` : dateLabel}
      onClose={onClose}
    >
      {entries && entries.length === 0 && <p className="body-text">No filled-in blocks with a task on this day.</p>}
      {entries && entries.length > 0 && (
        <div className="group sync-list">
          {entries.map((e) => {
            const disabled = e.status === "noIssue";
            const on = picked.has(e.taskId);
            const fail = failed.find((f) => f.title === e.title);
            return (
              <div key={e.taskId} className={`row sync-row ${disabled ? "off" : ""}`}>
                <input
                  type="checkbox"
                  checked={on}
                  disabled={disabled}
                  aria-label={`Send ${e.title}`}
                  onChange={() =>
                    setPicked((p) => {
                      const n = new Set(p);
                      n.has(e.taskId) ? n.delete(e.taskId) : n.add(e.taskId);
                      return n;
                    })
                  }
                />
                <div className="label">
                  <div className="sync-title">
                    {e.jiraKey && <span className="jira">{e.jiraKey}</span>}
                    {e.jiraKey ? e.title.replace(e.jiraKey, "").trim() : e.title}
                  </div>
                  <small className="num">
                    {e.status === "removed"
                      ? STATUS_TEXT.removed
                      : `${fmtDuration(Math.round(e.seconds / 60))} from ${clock(e.startTime)}, ${e.blocks} ${e.blocks === 1 ? "block" : "blocks"}. ${STATUS_TEXT[e.status]}${disabled ? ". Add a key like ABC-123 to the task name in History." : "."}`}
                  </small>
                  {!disabled && e.status !== "removed" && (
                    <textarea
                      className="field"
                      rows={Math.min(4, Math.max(1, (notes[e.taskId] ?? "").split("\n").length))}
                      value={notes[e.taskId] ?? ""}
                      aria-label={`Worklog note for ${e.title}`}
                      placeholder="Worklog note"
                      onChange={(ev) => {
                        setNotes((n) => ({ ...n, [e.taskId]: ev.target.value }));
                        if (!on) setPicked((p) => new Set(p).add(e.taskId));
                      }}
                    />
                  )}
                  {fail && (
                    <p className="error-text" role="alert">
                      {fail.error}
                    </p>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      )}
      {err && (
        <p className="error-text" role="alert" style={{ marginTop: 12 }}>
          {err}
        </p>
      )}
      <footer className="sheet-foot">
        <button className="btn plain" onClick={() => api.openLink("tempo-timesheet")}>
          Open Tempo
        </button>
        <span className="fill" />
        <button className="btn" onClick={onClose}>
          {failed.length ? "Close" : "Cancel"}
        </button>
        <button className="btn primary" onClick={send} disabled={busy || count === 0}>
          {busy ? "Sending…" : `Send ${count} ${count === 1 ? "worklog" : "worklogs"}`}
        </button>
      </footer>
    </Sheet>
  );
}

function ConnectFirst({ status, sub, onClose }: { status: IntegrationStatus; sub: string; onClose: () => void }) {
  return (
    <Sheet title="Send to Tempo" sub={sub} onClose={onClose}>
      <p className="body-text">
        Connect {status.jiraConnected ? "Tempo" : "Jira and Tempo"} in Settings first. Your blocks are grouped into one worklog per task, and you
        review them here before anything is sent.
      </p>
      <footer className="sheet-foot">
        <span className="fill" />
        <button className="btn" onClick={onClose}>
          Cancel
        </button>
        <button
          className="btn primary"
          onClick={() => {
            onClose();
            api.openMain("settings");
          }}
        >
          Open Settings
        </button>
      </footer>
    </Sheet>
  );
}

interface DayPlan {
  day: string;
  /** New or changed worklogs: what a range send pushes. */
  send: SyncEntry[];
  /** Left for the single-day review: deletions from Tempo, and tasks without a Jira key. */
  removed: number;
  noIssue: number;
}

/** Reads each day with filled-in blocks from the local database; nothing goes over the network. */
async function planRange(from: string, to: string): Promise<DayPlan[]> {
  const rows = await api.listCheckins(from, to);
  const days = [...new Set(rows.filter((c) => !c.missed && c.taskId !== null).map((c) => c.startedAt.slice(0, 10)))].sort();
  return Promise.all(
    days.map(async (day) => {
      const es = await api.syncPreview(day);
      return {
        day,
        send: es.filter((e) => e.status === "new" || e.status === "changed"),
        removed: es.filter((e) => e.status === "removed").length,
        noIssue: es.filter((e) => e.status === "noIssue").length,
      };
    }),
  );
}

const dayName = (day: string) => {
  const [y, m, d] = day.split("-").map(Number);
  return new Date(y, m - 1, d).toLocaleDateString([], { weekday: "short", day: "numeric", month: "short" });
};
const worklogs = (n: number) => `${n} ${n === 1 ? "worklog" : "worklogs"}`;

/** Send every new or changed worklog between two dates (inclusive). */
export function TempoRangeReview({ initialFrom, initialTo, onClose, onDone }: {
  initialFrom: string;
  initialTo: string;
  onClose: () => void;
  onDone: (m: string) => void;
}) {
  const [status] = useIntegration();
  const [from, setFrom] = useState(initialFrom);
  const [to, setTo] = useState(initialTo);
  const [plan, setPlan] = useState<DayPlan[] | null>(null);
  const [skipped, setSkipped] = useState<Set<string>>(new Set());
  const [progress, setProgress] = useState<string | null>(null);
  const [failed, setFailed] = useState<string[]>([]);
  const [err, setErr] = useState<string | null>(null);
  const [reload, setReload] = useState(0);
  const busy = progress !== null;
  // A half-typed date input reports "". YYYY-MM-DD strings compare in date order.
  const invalid = !from || !to ? "Pick both dates." : from > to ? "The start date is after the end date." : null;

  useEffect(() => {
    setPlan(null);
    if (invalid) return;
    let alive = true;
    planRange(from, to).then(
      (p) => alive && setPlan(p),
      (e) => alive && setErr(errText(e)),
    );
    return () => {
      alive = false;
    };
  }, [from, to, invalid, reload]);

  const changeDate = (set: (v: string) => void, v: string) => {
    set(v);
    setFailed([]);
    setErr(null);
  };

  if (status && !(status.jiraConnected && status.tempoConnected)) return <ConnectFirst status={status} sub="Custom range" onClose={onClose} />;

  const sendable = (plan ?? []).filter((d) => d.send.length > 0);
  const chosen = sendable.filter((d) => !skipped.has(d.day));
  const count = chosen.reduce((n, d) => n + d.send.length, 0);
  const seconds = chosen.reduce((n, d) => n + d.send.reduce((s, e) => s + e.seconds, 0), 0);
  const removed = (plan ?? []).reduce((n, d) => n + d.removed, 0);
  const noIssue = (plan ?? []).reduce((n, d) => n + d.noIssue, 0);

  const send = async () => {
    setFailed([]);
    setErr(null);
    let created = 0;
    let updated = 0;
    const problems: string[] = [];
    try {
      for (const [i, d] of chosen.entries()) {
        setProgress(`Sending day ${i + 1} of ${chosen.length}…`);
        // No description override: each worklog keeps its current note.
        const r = await api.syncPush(d.day, d.send.map((e) => ({ taskId: e.taskId })));
        created += r.created;
        updated += r.updated;
        problems.push(...r.failed.map((f) => `${dayName(d.day)}, ${f.title}: ${f.error}`));
      }
    } catch (e) {
      problems.push(errText(e));
    }
    setProgress(null);
    const parts = [created && `sent ${worklogs(created)}`, updated && `updated ${updated}`].filter(Boolean) as string[];
    const summary = parts.length ? parts.join(", ") : "nothing new to send";
    if (problems.length) {
      setFailed(problems);
      setErr(`Tempo: ${summary}. Some worklogs could not be sent.`);
      setReload((n) => n + 1);
    } else {
      onDone(`Tempo: ${summary[0].toUpperCase()}${summary.slice(1)}`);
    }
  };

  const close = () => {
    if (!busy) onClose();
  };

  return (
    <Sheet
      title="Send a date range to Tempo"
      sub={count ? `${fmtDuration(Math.round(seconds / 60))} across ${chosen.length} ${chosen.length === 1 ? "day" : "days"}.` : "Both days are included."}
      onClose={close}
    >
      <div style={{ display: "flex", gap: 8, alignItems: "center", marginBottom: 14 }}>
        <span className="caption">From</span>
        <input className="field num" type="date" aria-label="From date" max={ymd(new Date())} value={from} disabled={busy} onChange={(e) => changeDate(setFrom, e.target.value)} autoFocus />
        <span className="caption">to</span>
        <input className="field num" type="date" aria-label="To date" max={ymd(new Date())} value={to} disabled={busy} onChange={(e) => changeDate(setTo, e.target.value)} />
      </div>
      {invalid ? (
        <p className="error-text" role="alert">
          {invalid}
        </p>
      ) : !plan ? (
        !err && <p className="body-text">Checking these days…</p>
      ) : sendable.length === 0 ? (
        <p className="body-text">Nothing new to send between these dates.</p>
      ) : (
        <div className="group sync-list">
          {sendable.map((d) => (
            <label key={d.day} className="row sync-row">
              <input
                type="checkbox"
                checked={!skipped.has(d.day)}
                disabled={busy}
                onChange={() =>
                  setSkipped((p) => {
                    const n = new Set(p);
                    n.has(d.day) ? n.delete(d.day) : n.add(d.day);
                    return n;
                  })
                }
              />
              <div className="label">
                <div className="sync-title">
                  {dayName(d.day)}, {fmtDuration(Math.round(d.send.reduce((s, e) => s + e.seconds, 0) / 60))}
                </div>
                <small className="num">
                  {d.send
                    .map((e) => `${e.jiraKey} ${fmtDuration(Math.round(e.seconds / 60))}${e.status === "changed" ? " (changed)" : ""}`)
                    .join(" · ")}
                </small>
              </div>
            </label>
          ))}
        </div>
      )}
      {!invalid && (removed > 0 || noIssue > 0) && (
        <p className="body-text">
          Not included:{" "}
          {[removed && `${removed} to remove from Tempo`, noIssue && `${noIssue} without a Jira key`].filter(Boolean).join(", ")}. Review those one day at a
          time.
        </p>
      )}
      {err && (
        <p className="error-text" role="alert" style={{ marginTop: 12 }}>
          {err}
        </p>
      )}
      {failed.map((f) => (
        <p key={f} className="error-text">
          {f}
        </p>
      ))}
      <footer className="sheet-foot">
        <button className="btn plain" onClick={() => api.openLink("tempo-timesheet")}>
          Open Tempo
        </button>
        <span className="fill" />
        <button className="btn" onClick={close} disabled={busy}>
          {failed.length ? "Close" : "Cancel"}
        </button>
        <button className="btn primary" onClick={send} disabled={busy || !!invalid || count === 0}>
          {progress ?? `Send ${worklogs(count)}`}
        </button>
      </footer>
    </Sheet>
  );
}
