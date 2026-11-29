import { getCurrentWindow } from "@tauri-apps/api/window";
import { type ReactNode, createContext, useContext, useEffect, useState } from "react";
import { api, mmss, useEvent, useSettings, useSnapshot } from "../api";
import { Icon, type IconName } from "../components/Icon";
import History from "./History";
import Questions from "./Questions";
import SettingsPage from "./Settings";
import Today from "./Today";

export type Section = "today" | "history" | "questions" | "settings";

/** System Settings–style coloured tiles. */
const NAV: { id: Section; label: string; icon: IconName; tile: string }[] = [
  { id: "today", label: "Today", icon: "today", tile: "#0a84ff" },
  { id: "history", label: "History", icon: "history", tile: "#ff9f0a" },
  { id: "questions", label: "Questions", icon: "questions", tile: "#bf5af2" },
  { id: "settings", label: "Settings", icon: "settings", tile: "#8e8e93" },
];

/** Pages render their toolbar controls into the window toolbar through this slot. */
const ToolbarSlot = createContext<(n: ReactNode) => void>(() => {});
export function useToolbar(node: ReactNode, deps: unknown[]) {
  const set = useContext(ToolbarSlot);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  useEffect(() => set(node), deps);
  useEffect(() => () => set(null), [set]);
}

export default function App() {
  const [section, setSection] = useState<Section>("today");
  const [tools, setTools] = useState<ReactNode>(null);
  const [settings] = useSettings();

  const [review, setReview] = useState<{ n: number; day?: string }>({ n: 0 });
  useEvent<string>("main:navigate", (s) => {
    if (s.startsWith("history-review")) {
      setSection("history");
      setReview((r) => ({ n: r.n + 1, day: s.split(":")[1] }));
    } else if (NAV.some((n) => n.id === s)) setSection(s as Section);
  });

  // Theme: CSS tokens + the native window appearance (so the vibrancy sidebar matches).
  useEffect(() => {
    if (!settings) return;
    const root = document.documentElement;
    root.dataset.theme = settings.theme;
    if (settings.accent && settings.accent !== "system") root.style.setProperty("--user-accent", settings.accent);
    else root.style.removeProperty("--user-accent");
    getCurrentWindow()
      .setTheme(settings.theme === "system" ? null : settings.theme)
      .catch(() => {});
  }, [settings?.theme, settings?.accent]);

  // First launch opens Settings so the schedule gets set up.
  useEffect(() => {
    if (settings && !settings.onboarded) {
      setSection("settings");
      api.saveSettings({ ...settings, onboarded: true });
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [settings?.onboarded]);

  const current = NAV.find((n) => n.id === section)!;

  return (
    <ToolbarSlot.Provider value={setTools}>
      <div className="shell">
        <aside className="side" data-tauri-drag-region>
          <nav aria-label="Sections" style={{ display: "flex", flexDirection: "column", gap: 1 }}>
            {NAV.map((n) => (
              <button
                key={n.id}
                className="navlink"
                aria-current={section === n.id ? "page" : undefined}
                onClick={() => setSection(n.id)}
              >
                <span className="tile" style={{ background: n.tile }}>
                  <Icon name={n.icon} size={13} />
                </span>
                {n.label}
              </button>
            ))}
          </nav>
          <div className="fill" data-tauri-drag-region />
          <NowCard />
        </aside>
        <main className="content">
          <header className="toolbar" data-tauri-drag-region>
            <span className="title">{current.label}</span>
            <span className="fill" data-tauri-drag-region />
            {tools}
          </header>
          {section === "today" && <Today />}
          {section === "history" && <History openReview={review} />}
          {section === "questions" && <Questions />}
          {section === "settings" && <SettingsPage />}
        </main>
      </div>
    </ToolbarSlot.Provider>
  );
}

function NowCard() {
  const snap = useSnapshot();
  if (!snap) return null;
  const total = Math.max(1, snap.cyclesBeforeLongBreak);
  const idle = snap.phase === "idle";
  const phase = snap.paused
    ? "Paused"
    : snap.phase === "work"
      ? `Focus block ${(snap.cycle % total) + 1} of ${total}`
      : snap.phase === "shortBreak"
        ? "Short break"
        : snap.phase === "longBreak"
          ? "Long break"
          : "Not running";
  return (
    <section className="now" aria-label="Timer">
      <div className="phase">{phase}</div>
      <div className="time">{idle ? "––:––" : mmss(snap.remaining)}</div>
      <div className="task">{snap.currentTask ?? "No task yet"}</div>
      <div className="iconbar">
        {idle ? (
          <button className="iconbtn primary" onClick={() => api.start("work")} aria-label="Start focus" title="Start focus">
            <Icon name="play" size={13} />
          </button>
        ) : (
          <button
            className="iconbtn primary"
            onClick={() => (snap.paused ? api.resume() : api.pause())}
            aria-label={snap.paused ? "Resume" : "Pause"}
            title={snap.paused ? "Resume" : "Pause"}
          >
            <Icon name={snap.paused ? "play" : "pause"} size={13} />
          </button>
        )}
        {!idle && (
          <button className="iconbtn" onClick={() => api.skip()} aria-label="Skip to next phase" title="Skip">
            <Icon name="skip" size={13} />
          </button>
        )}
        <button className="iconbtn" onClick={() => api.checkinNow()} aria-label="Check in now" title="Check in now">
          <Icon name="pen" size={13} />
        </button>
        {!idle && (
          <button className="iconbtn" onClick={() => api.stop()} aria-label="Stop for today" title="Stop for today">
            <Icon name="stop" size={11} />
          </button>
        )}
      </div>
    </section>
  );
}

/** Native macOS switch (WebKit draws it when the `switch` attribute is present). */
export function Toggle({ checked, onChange, label }: { checked: boolean; onChange: (v: boolean) => void; label: string }) {
  return (
    <label className="switch">
      <input
        type="checkbox"
        {...{ switch: "" }}
        aria-label={label}
        checked={checked}
        onChange={(e) => onChange(e.target.checked)}
      />
    </label>
  );
}

export function useToast() {
  const [msg, setMsg] = useState<string | null>(null);
  useEffect(() => {
    if (!msg) return;
    const id = setTimeout(() => setMsg(null), 2400);
    return () => clearTimeout(id);
  }, [msg]);
  return [msg ? <div className="toast" role="status">{msg}</div> : null, setMsg] as const;
}

/** Apple system colours for tasks (stable order). */
export const TASK_COLORS = ["#0a84ff", "#ff9f0a", "#30d158", "#bf5af2", "#ff375f", "#64d2ff", "#ffd60a", "#ac8e68"];
