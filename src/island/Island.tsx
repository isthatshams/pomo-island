import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  type AnswerMap,
  type Geometry,
  type Notice,
  type PendingCheckin,
  type Question,
  type Task,
  api,
  hhmm,
  isEmptyAnswer,
  isVisible,
  mmss,
  useEvent,
  useSettings,
  useSnapshot,
} from "../api";
import { Icon } from "../components/Icon";
import { QuestionForm } from "../components/QuestionForm";
import "./skin.css";
import "./island.css";

type Mode = "hidden" | "pill" | "status" | "checkin" | "notice";
const EXPANDED: ReadonlySet<Mode> = new Set(["status", "checkin", "notice"]);
const WIDTH: Record<string, number> = { status: 420, checkin: 500, notice: 400 };
const WING = 58; // compact live-activity width beside the notch, each side
const RADIUS = { compact: 12, expanded: 32 }; // Alcove: 12 → ~32
const SETTLE_MS = 950; // longest spring (width close, 0.87 s) + margin

export default function Island() {
  const snap = useSnapshot();
  const [settings] = useSettings();
  const [geo, setGeo] = useState<Geometry>({ hasNotch: false, notchWidth: 0, topInset: 24, screenWidth: 1440 });
  const [mode, setMode] = useState<Mode>("hidden");
  const [shown, setShown] = useState<Mode>("hidden"); // expanded content on screen (lags behind on collapse)
  const [pending, setPending] = useState<PendingCheckin | null>(null);
  const [notice, setNotice] = useState<Notice | null>(null);
  const queue = useRef<Notice[]>([]);
  const [questions, setQuestions] = useState<Question[]>([]);
  const [tasks, setTasks] = useState<Task[]>([]);
  const [answers, setAnswers] = useState<AnswerMap>({});
  const [errors, setErrors] = useState<Set<number>>(new Set());
  const [flash, setFlash] = useState(false);
  const [contentH, setContentH] = useState(0);
  const lastActivity = useRef(Date.now());
  const hoverOpened = useRef(false);
  const leaveTimer = useRef<number | undefined>(undefined);

  useEffect(() => {
    const root = document.documentElement.style;
    if (settings?.accent && settings.accent !== "system") root.setProperty("--user-accent", settings.accent);
    else root.removeProperty("--user-accent");
  }, [settings?.accent]);

  const refreshGeo = useCallback(() => api.islandGeometry().then(setGeo), []);
  useEffect(() => {
    refreshGeo();
  }, [refreshGeo]);

  // ---------- resting state ----------
  const islandMode = settings?.islandMode ?? "hover";
  const running = !!snap && (snap.phase !== "idle" || snap.hasPending || snap.away);
  const restMode: Mode = flash || (islandMode === "always" && running) ? "pill" : "hidden";
  const restRef = useRef(restMode);
  restRef.current = restMode;

  useEffect(() => {
    if (!hoverOpened.current) setMode((m) => (m === "pill" || m === "hidden" ? restMode : m));
  }, [restMode]);

  const collapse = useCallback(() => {
    hoverOpened.current = false;
    setErrors(new Set());
    const next = queue.current.shift();
    if (next) {
      setNotice(next);
      setMode("notice");
    } else setMode(restRef.current);
  }, []);

  // ---------- hover: reveal from the notch; on leave, collapse to the pill, then hide ----------
  useEvent<boolean>(
    "island:hover",
    (inside) => {
      if (islandMode === "checkins") return;
      clearTimeout(leaveTimer.current);
      if (inside) {
        setMode((m) => {
          if (m !== "hidden" && m !== "pill") return m;
          hoverOpened.current = true;
          return "status";
        });
      } else if (hoverOpened.current) {
        leaveTimer.current = window.setTimeout(() => {
          hoverOpened.current = false;
          setMode((m) => (m === "status" ? "pill" : m));
          leaveTimer.current = window.setTimeout(() => setMode((m) => (m === "pill" ? restRef.current : m)), 300);
        }, 160);
      }
    },
    [islandMode],
  );

  // ---------- events from Rust ----------
  const noticeRef = useRef(notice);
  noticeRef.current = notice;
  const dropQueuedBreakTime = () => (queue.current = queue.current.filter((n) => n.kind !== "breakTime"));

  useEvent<PendingCheckin>(
    "island:checkin",
    async (p) => {
      const [qs, ts, cur] = await Promise.all([api.listQuestions(), api.listTasks(), api.currentTask(), refreshGeo()]);
      const init: AnswerMap = {};
      const taskQ = qs.find((q) => q.type === "task");
      if (taskQ && cur) init[taskQ.id] = cur.title;
      clearTimeout(leaveTimer.current);
      hoverOpened.current = false;
      // A check-in covers the break question: ask it again once this is answered.
      if (live.current.mode === "notice" && noticeRef.current?.kind === "breakTime") {
        dropQueuedBreakTime();
        queue.current.push(noticeRef.current);
      }
      setQuestions(qs);
      setTasks(ts);
      setAnswers(init);
      setErrors(new Set());
      setPending(p);
      lastActivity.current = Date.now();
      setMode("checkin");
    },
    [refreshGeo],
  );

  useEvent<Notice>(
    "island:notice",
    (n) => {
      if (mode === "checkin") {
        if (n.kind === "breakTime") dropQueuedBreakTime();
        queue.current.push(n);
      } else {
        hoverOpened.current = false;
        setNotice(n);
        setMode("notice");
      }
    },
    [mode],
  );

  // ---------- geometry ----------
  const pill = useMemo(() => {
    const h = Math.max(24, Math.round(geo.topInset));
    return { w: geo.hasNotch ? Math.round(geo.notchWidth + WING * 2) : 184, h: geo.hasNotch ? h : h + 4 };
  }, [geo]);

  const expanded = EXPANDED.has(mode);
  const target =
    mode === "hidden"
      ? { w: geo.hasNotch ? Math.round(geo.notchWidth) : 120, h: geo.hasNotch ? pill.h : 6, rb: RADIUS.compact - 2 }
      : expanded
        ? { w: WIDTH[mode], h: Math.max(pill.h + 44, contentH), rb: RADIUS.expanded }
        : { w: pill.w, h: pill.h, rb: geo.hasNotch ? RADIUS.compact : pill.h / 2 };
  const W = target.w;
  const H = target.h;

  const prevArea = useRef(0);
  const shrinking = target.w * target.h < prevArea.current;
  useEffect(() => {
    prevArea.current = target.w * target.h;
  });

  // Native window: grow *before* the animation, shrink or hide *after* it.
  const win = useRef({ w: 0, h: 0, visible: false });
  const live = useRef({ mode, W, H });
  live.current = { mode, W, H };

  const settle = useCallback(() => {
    const { mode: m, W: w, H: h } = live.current;
    if (m === "hidden") {
      if (win.current.visible) {
        win.current = { w: 0, h: 0, visible: false };
        api.islandHide();
      }
      setShown("hidden");
      return;
    }
    // While expanded, never shrink the window under the shape: resizing a live NSPanel moves its
    // origin and the webview repaints a frame later, which reads as a shake. It only shrinks once
    // the island is back to the pill.
    if (EXPANDED.has(m)) return;
    if (win.current.w !== w || win.current.h !== h) {
      win.current = { w, h, visible: true };
      api.islandLayout(w, h, false);
    }
    setShown(m);
  }, []);

  const lastMode = useRef<Mode>("hidden");
  useEffect(() => {
    const wantsKeys = mode === "checkin";
    // Take focus only when the check-in opens. This effect also runs whenever the content changes
    // height (the task suggestions do on every letter), and refocusing the native window then
    // interrupts typing.
    const focus = wantsKeys && lastMode.current !== "checkin";
    lastMode.current = mode;
    if (mode !== "hidden") {
      const cur = win.current;
      if (!cur.visible || W > cur.w || H > cur.h || focus) {
        // springs overshoot ~1–6 %; leave room so the bounce isn't clipped by the window
        const w = Math.max(W + 8, cur.visible ? cur.w : 0);
        const h = Math.max(H + Math.ceil(H * 0.07), cur.visible ? cur.h : 0);
        win.current = { w, h, visible: true };
        api.islandLayout(w, h, focus);
      }
    }
    if (!wantsKeys) api.islandReleaseFocus();
    if (EXPANDED.has(mode)) setShown(mode);
    const fallback = window.setTimeout(settle, SETTLE_MS); // in case no transition fires
    return () => clearTimeout(fallback);
  }, [mode, W, H, settle]);

  // measure expanded content
  const ro = useRef<ResizeObserver | null>(null);
  const bodyRef = useCallback((el: HTMLDivElement | null) => {
    if (!el) return;
    ro.current?.disconnect();
    ro.current = new ResizeObserver(() => setContentH((h) => (Math.abs(h - el.offsetHeight) < 2 ? h : el.offsetHeight)));
    ro.current.observe(el);
    setContentH(el.offsetHeight);
  }, []);
  useEffect(() => () => ro.current?.disconnect(), []);

  // ---------- check-in actions ----------
  const visibleQs = questions.filter((q) => isVisible(q, answers));

  const submit = useCallback(async (skipBreak = false) => {
    const missing = new Set(visibleQs.filter((q) => q.required && isEmptyAnswer(answers[q.id])).map((q) => q.id));
    if (missing.size) return setErrors(missing);
    const payload: AnswerMap = {};
    for (const q of visibleQs) payload[q.id] = answers[q.id] ?? null;
    try {
      await api.submitCheckin(payload);
      if (skipBreak) {
        // A "time for a break" notice queued behind this check-in no longer applies.
        queue.current = queue.current.filter((n) => n.kind !== "breakReady");
        await api.skipBreak();
      }
      setPending(null);
      setFlash(true);
      setTimeout(() => setFlash(false), 1500);
      collapse();
    } catch (e) {
      console.error(e);
    }
  }, [visibleQs, answers, collapse]);

  const snooze = useCallback(async () => {
    await (pending?.manual ? api.skipCheckin() : api.snoozeCheckin());
    setPending(null);
    collapse();
  }, [pending, collapse]);

  const skip = useCallback(async () => {
    await api.skipCheckin();
    setPending(null);
    collapse();
  }, [collapse]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      lastActivity.current = Date.now();
      if (mode === "checkin") {
        if (e.key === "Escape") {
          e.preventDefault();
          snooze();
        } else if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
          e.preventDefault();
          submit();
        } else if (/^[0-9]$/.test(e.key) && !isTyping(e.target)) {
          const rq = visibleQs.find((q) => q.type === "rating");
          if (!rq) return;
          const n = e.key === "0" ? 10 : Number(e.key);
          if (n >= (rq.options.min ?? 1) && n <= (rq.options.max ?? 5)) setAnswers((a) => ({ ...a, [rq.id]: n }));
        }
      } else if (e.key === "Escape" && (mode === "status" || mode === "notice")) collapse();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [mode, snooze, submit, visibleQs, collapse]);

  // ignored check-ins snooze themselves
  useEffect(() => {
    if (mode !== "checkin" || !settings?.autoDismissSeconds) return;
    const id = setInterval(() => {
      if (Date.now() - lastActivity.current > settings.autoDismissSeconds * 1000) snooze();
    }, 1000);
    return () => clearInterval(id);
  }, [mode, settings?.autoDismissSeconds, snooze]);

  // the daily break was taken or called off elsewhere: its question no longer applies
  const wasDue = useRef(false);
  useEffect(() => {
    const due = !!snap?.breakDue;
    if (wasDue.current && !due) {
      dropQueuedBreakTime();
      if (mode === "notice" && notice?.kind === "breakTime") collapse();
    }
    wasDue.current = due;
  }, [snap?.breakDue, mode, notice, collapse]);

  // informational notices close on their own
  useEffect(() => {
    if (mode !== "notice" || !notice) return;
    // Left unanswered, the break question counts as "stay working"; the reminder brings it back.
    if (notice.kind === "breakTime") {
      const id = setTimeout(collapse, 60_000);
      return () => clearTimeout(id);
    }
    if (notice.kind === "welcomeBack" || notice.kind === "dayDone" || notice.kind === "tempoSent") {
      const id = setTimeout(collapse, 9000);
      return () => clearTimeout(id);
    }
  }, [mode, notice, collapse]);

  if (!snap) return null;

  const isBreak = snap.phase === "shortBreak" || snap.phase === "longBreak";
  const progress = snap.duration ? 1 - snap.remaining / snap.duration : 0;
  const total = Math.max(1, snap.cyclesBeforeLongBreak);
  const phaseText = snap.paused
    ? "Paused"
    : snap.phase === "work"
      ? `Focus block ${(snap.cycle % total) + 1} of ${total}`
      : snap.dailyBreak
        ? "Daily break"
        : snap.phase === "shortBreak"
        ? "Short break"
        : snap.phase === "longBreak"
          ? "Long break"
          : "Not running";
  const leaving = EXPANDED.has(shown) && !expanded;

  return (
    <div className={`stage isl ${isBreak ? "is-break" : ""} ${snap.paused ? "is-paused" : ""}`}>
      <div
        className={`shape ${shrinking ? "shrinking" : ""}`}
        style={
          {
            width: target.w,
            height: target.h,
            opacity: mode === "hidden" && !geo.hasNotch ? 0 : 1,
            "--rb": `${target.rb}px`,
          } as React.CSSProperties
        }
        onTransitionEnd={(e) => {
          if (e.target === e.currentTarget && e.propertyName === "width") settle(); // width is the longest spring
        }}
        onMouseMove={() => (lastActivity.current = Date.now())}
        onMouseDown={() => (lastActivity.current = Date.now())}
      >
        <div className="clip">
          {!expanded && (
            <button
              className={`pill ${mode === "pill" ? "" : "off"}`}
              style={{ height: pill.h }}
              tabIndex={-1}
              onClick={() => {
                hoverOpened.current = true;
                setMode("status");
              }}
              aria-label="Show timer controls"
            >
              {flash ? <Icon name="check" size={15} className="saved" /> : <Ring progress={progress} pending={snap.hasPending} />}
              <span className={flash ? "saved" : "time"}>
                {flash ? "Saved" : snap.away ? "Away" : snap.phase === "idle" ? "" : mmss(snap.remaining)}
              </span>
            </button>
          )}

          {EXPANDED.has(shown) && (
            <div key={shown} ref={bodyRef} className={`body ${leaving ? "leaving" : ""}`} style={{ paddingTop: pill.h + 12 }}>
              {shown === "checkin" && pending && (
                <>
                  <div className="head">
                    <h2>{pending.manual ? "Check in" : "Block finished"}</h2>
                    <span className="range">
                      {hhmm(pending.startedAt)} – {hhmm(pending.endedAt)}
                    </span>
                  </div>
                  <QuestionForm
                    questions={questions}
                    answers={answers}
                    onChange={(id, v) => {
                      setAnswers((a) => ({ ...a, [id]: v }));
                      setErrors((er) => {
                        if (!er.has(id)) return er;
                        const n = new Set(er);
                        n.delete(id);
                        return n;
                      });
                    }}
                    tasks={tasks}
                    errors={errors}
                    onSubmit={() => submit()}
                    autoFocus
                  />
                  {/* Saving is the main choice (what happens next); putting it off stays quiet. */}
                  <div className="next">
                    {snap.onBreak ? (
                      <>
                        <button className="choice primary" onClick={() => submit()}>
                          <Icon name="cup" size={19} />
                          <span>
                            <b>Save & take break</b>
                            <small>
                              {isBreak ? `${mmss(snap.remaining)} ${snap.paused ? "left, paused" : "left"}` : "Start it when you're ready"}
                            </small>
                          </span>
                          <kbd>return</kbd>
                        </button>
                        <button className="choice" onClick={() => submit(true)}>
                          <Icon name="skip" size={17} />
                          <span>
                            <b>Save & skip break</b>
                            <small>Next focus block starts now</small>
                          </span>
                        </button>
                      </>
                    ) : (
                      <button className="choice primary single" onClick={() => submit()}>
                        <Icon name="check" size={17} />
                        <b>Save</b>
                        <kbd>return</kbd>
                      </button>
                    )}
                  </div>
                  <div className="later">
                    <button onClick={snooze}>
                      {!pending.manual && <Icon name="clock" size={13} />}
                      {pending.manual ? "Cancel" : `Remind me in ${settings?.snoozeMinutes ?? 5} min`}
                      <kbd>esc</kbd>
                    </button>
                    {!pending.manual && (
                      <button onClick={skip} title="Keeps the time slot so you can fill it in from History">
                        Mark as missed
                      </button>
                    )}
                  </div>
                </>
              )}

              {shown === "status" && (
                <>
                  <div className="live">
                    {snap.phase === "idle" ? (
                      <button className="round tint" onClick={() => api.start("work")} aria-label="Start focus" title="Start focus">
                        <Icon name="play" size={18} />
                      </button>
                    ) : (
                      <button
                        className="round tint"
                        onClick={() => (snap.paused ? api.resume() : api.pause())}
                        aria-label={snap.paused ? "Resume" : "Pause"}
                        title={snap.paused ? "Resume" : "Pause"}
                      >
                        <Icon name={snap.paused ? "play" : "pause"} size={18} />
                      </button>
                    )}
                    {snap.phase !== "idle" && (
                      <button className="round lg" onClick={() => api.skip()} aria-label="Skip to next phase" title="Skip">
                        <Icon name="skip" size={17} />
                      </button>
                    )}
                    <span className="fill" />
                    <div className="readout">
                      <div className="phase">{phaseText}</div>
                      <div className="big">{snap.phase === "idle" ? "Start" : mmss(snap.remaining)}</div>
                    </div>
                  </div>
                  {snap.phase !== "idle" && (
                    <div className="progress">
                      <i style={{ width: `${progress * 100}%` }} />
                    </div>
                  )}
                  <div className="subrow">
                    <span className="task">
                      {snap.currentTask ? <b>{snap.currentTask}</b> : "No task yet"}
                    </span>
                    <button className="glyph" onClick={() => api.checkinNow()} aria-label="Check in now" title="Check in now">
                      <Icon name="pen" size={15} />
                    </button>
                    <button
                      className="glyph"
                      onClick={() => {
                        api.openMain();
                        collapse();
                      }}
                      aria-label="Open Pomo Island"
                      title="Open Pomo Island"
                    >
                      <Icon name="open" size={15} />
                    </button>
                  </div>
                </>
              )}

              {shown === "notice" && notice && (
                <div className="notice">
                  <div className="head" style={{ marginBottom: 0 }}>
                    <h2>{notice.title}</h2>
                  </div>
                  <p>{notice.body}</p>
                  <div className="foot">
                    {notice.kind === "breakTime" && (
                      <button className="quiet" onClick={() => (api.dismissDailyBreak(), collapse())}>
                        Skip today
                      </button>
                    )}
                    <span className="hint" />
                    {notice.kind === "breakTime" && (
                      <>
                        <button className="ibtn" onClick={() => (api.deferDailyBreak(), collapse())}>
                          Stay working
                        </button>
                        <button className="ibtn solid" onClick={() => (api.takeDailyBreak(), collapse())}>
                          Take break
                        </button>
                      </>
                    )}
                    {notice.kind === "breakReady" && (
                      <>
                        <button className="ibtn" onClick={() => (api.start("work"), collapse())}>
                          Keep working
                        </button>
                        <button className="ibtn solid" onClick={() => (api.start("break"), collapse())}>
                          Start break
                        </button>
                      </>
                    )}
                    {notice.kind === "breakOver" && (
                      <>
                        <button className="ibtn" onClick={collapse}>
                          Not now
                        </button>
                        <button className="ibtn solid" onClick={() => (api.start("work"), collapse())}>
                          Start focus
                        </button>
                      </>
                    )}
                    {notice.kind === "welcomeBack" && (
                      <>
                        <button className="ibtn" onClick={collapse}>
                          Dismiss
                        </button>
                        <button className="ibtn solid" onClick={() => (api.openMain("history"), collapse())}>
                          Fill it in
                        </button>
                      </>
                    )}
                    {notice.kind === "tempoSent" && (
                      <button className="ibtn" onClick={collapse}>
                        Done
                      </button>
                    )}
                    {notice.kind === "tempoFailed" && (
                      <>
                        <button className="ibtn" onClick={collapse}>
                          Later
                        </button>
                        <button
                          className="ibtn solid"
                          onClick={() => {
                            collapse();
                            api.openMain(`history-review:${notice.day ?? ""}`);
                          }}
                        >
                          Review
                        </button>
                      </>
                    )}
                    {notice.kind === "dayDone" && (
                      <>
                        <button className="ibtn" onClick={collapse}>
                          Done
                        </button>
                        <button
                          className="ibtn solid"
                          onClick={() => {
                            collapse();
                            api.openMain("history-review");
                          }}
                        >
                          Review the day
                        </button>
                      </>
                    )}
                  </div>
                </div>
              )}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}

function isTyping(t: EventTarget | null) {
  const el = t as HTMLElement | null;
  return !!el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.isContentEditable);
}

function Ring({ progress, pending }: { progress: number; pending: boolean }) {
  const r = 7.2;
  const c = 2 * Math.PI * r;
  return (
    <svg width="20" height="20" viewBox="0 0 20 20" className="ring" aria-hidden="true">
      <circle cx="10" cy="10" r={r} className="track" />
      <circle cx="10" cy="10" r={r} className="prog" strokeDasharray={c} strokeDashoffset={c * (1 - progress)} transform="rotate(-90 10 10)" />
      {pending && <circle cx="16.5" cy="3.5" r="2.8" className="badge" />}
    </svg>
  );
}
