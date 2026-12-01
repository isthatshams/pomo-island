import { useRef, useState } from "react";
import { type IslandMode, type Settings, type Theme, api, useSettings } from "../api";
import { Toggle, useToast } from "./App";
import { SyncSection } from "./Sync";
import { UpdateSection } from "./Updates";

const DAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
/** The macOS accent palette; "system" follows System Settings → Appearance. */
const ACCENTS: [string, string][] = [
  ["system", "Multicolour (follow macOS)"],
  ["#007AFF", "Blue"],
  ["#A550A7", "Purple"],
  ["#F74F9E", "Pink"],
  ["#FF5257", "Red"],
  ["#F7821B", "Orange"],
  ["#FFC600", "Yellow"],
  ["#62BA46", "Green"],
  ["#8C8C8C", "Graphite"],
];
const THEMES: { value: Theme; label: string; wall: string; win: string }[] = [
  { value: "system", label: "Auto", wall: "linear-gradient(90deg,#9ecbf5 50%,#1d3557 50%)", win: "linear-gradient(90deg,#fff 50%,#2c2c2e 50%)" },
  { value: "light", label: "Light", wall: "linear-gradient(160deg,#a8d8ff,#6aa6e8)", win: "#fff" },
  { value: "dark", label: "Dark", wall: "linear-gradient(160deg,#1d3557,#0b1a30)", win: "#2c2c2e" },
];
const ISLAND_MODES: { value: IslandMode; label: string; hint: string }[] = [
  { value: "hover", label: "On hover", hint: "Hidden until you point at the notch. Leave it and it tucks away again." },
  { value: "always", label: "Always", hint: "A small live timer stays around the notch while a block runs." },
  { value: "checkins", label: "Check-ins only", hint: "Appears only when it's time to check in." },
];

export default function SettingsPage() {
  const [settings, setSettings] = useSettings();
  const [toast, setToast] = useToast();
  const saveTimer = useRef<number | undefined>(undefined);

  if (!settings) return null;

  // Optimistic update, debounced save.
  const set = <K extends keyof Settings>(key: K, value: Settings[K]) => {
    const next = { ...settings, [key]: value };
    setSettings(next);
    clearTimeout(saveTimer.current);
    saveTimer.current = window.setTimeout(() => {
      api.saveSettings(next).catch((e) => setToast(`Couldn't save: ${e}`));
    }, 300);
  };

  const num = (key: keyof Settings, min: number, max: number, label: string) => (
    <input
      className="field w-num num"
      type="number"
      min={min}
      max={max}
      aria-label={label}
      value={settings[key] as number}
      onChange={(e) => {
        const v = Number(e.target.value);
        if (!Number.isNaN(v)) set(key, Math.max(min, Math.min(max, v)) as never);
      }}
    />
  );

  return (
    <div className="page">
      <section className="section">
      <h2 className="section-title">Schedule</h2>
      <div className="group">
        <div className="row">
          <div className="label">
            <span>Work days</span>
            <small>The timer starts by itself only on these days.</small>
          </div>
          <div className="daypick" role="group" aria-label="Work days">
            {DAYS.map((d, i) => {
              const on = settings.activeDays.includes(i);
              return (
                <button
                  key={d}
                  aria-pressed={on}
                  aria-label={d}
                  title={d}
                  onClick={() => set("activeDays", on ? settings.activeDays.filter((x) => x !== i) : [...settings.activeDays, i])}
                >
                  {d.slice(0, 2)}
                </button>
              );
            })}
          </div>
        </div>
        <div className="row">
          <div className="label">
            <span>Working hours</span>
          </div>
          <input className="field w-time num" type="time" value={settings.workStart} onChange={(e) => set("workStart", e.target.value)} aria-label="Start of working hours" />
          <span className="value">to</span>
          <input className="field w-time num" type="time" value={settings.workEnd} onChange={(e) => set("workEnd", e.target.value)} aria-label="End of working hours" />
        </div>
        <div className="row">
          <div className="label">
            <span>Start when working hours begin</span>
            <small>Once a day, as soon as you use the keyboard or mouse.</small>
          </div>
          <Toggle checked={settings.autoStartOnSchedule} onChange={(v) => set("autoStartOnSchedule", v)} label="Start when working hours begin" />
        </div>
        <div className="row">
          <div className="label">
            <span>Stop when working hours end</span>
            <small>Blocks you start yourself after hours keep going.</small>
          </div>
          <Toggle checked={settings.stopOutsideHours} onChange={(v) => set("stopOutsideHours", v)} label="Stop when working hours end" />
        </div>
        <div className="row">
          <div className="label">
            <span>Open at login</span>
          </div>
          <Toggle checked={settings.launchAtLogin} onChange={(v) => set("launchAtLogin", v)} label="Open at login" />
        </div>
      </div>
      </section>

      <section className="section">
      <h2 className="section-title">Timer</h2>
      <div className="group">
        <div className="row">
          <div className="label">
            <span>Focus block</span>
            <small>How often you're asked what you're working on.</small>
          </div>
          {num("workMinutes", 1, 240, "Focus block length in minutes")}
          <span className="unit">min</span>
        </div>
        <div className="row">
          <div className="label">
            <span>Short break</span>
          </div>
          {num("shortBreakMinutes", 1, 120, "Short break length in minutes")}
          <span className="unit">min</span>
        </div>
        <div className="row">
          <div className="label">
            <span>Long break</span>
          </div>
          {num("longBreakMinutes", 1, 240, "Long break length in minutes")}
          <span className="unit">min</span>
        </div>
        <div className="row">
          <div className="label">
            <span>Long break after</span>
          </div>
          {num("cyclesBeforeLongBreak", 1, 12, "Blocks before a long break")}
          <span className="unit">blocks</span>
        </div>
        <div className="row">
          <div className="label">
            <span>Start breaks automatically</span>
          </div>
          <Toggle checked={settings.autoStartBreaks} onChange={(v) => set("autoStartBreaks", v)} label="Start breaks automatically" />
        </div>
        <div className="row">
          <div className="label">
            <span>Start the next block automatically</span>
          </div>
          <Toggle checked={settings.autoStartWork} onChange={(v) => set("autoStartWork", v)} label="Start the next block automatically" />
        </div>
        <div className="row">
          <div className="label">
            <span>Pause during sleep</span>
            <small>A focus block freezes while the computer or screen sleeps and carries on when you're back. Time asleep isn't logged.</small>
          </div>
          <Toggle checked={settings.pauseOnSleep} onChange={(v) => set("pauseOnSleep", v)} label="Pause during sleep" />
        </div>
      </div>
      </section>

      <section className="section">
      <h2 className="section-title">Daily break</h2>
      <div className="group">
        <div className="row">
          <div className="label">
            <span>Break at a set time</span>
            <small>On work days, the island tells you when it starts. Take it, or stay working and be reminded.</small>
          </div>
          <Toggle checked={settings.breakTimeEnabled} onChange={(v) => set("breakTimeEnabled", v)} label="Break at a set time" />
        </div>
        {settings.breakTimeEnabled && (
          <>
            <div className="row">
              <div className="label">
                <span>Starts at</span>
              </div>
              <input className="field w-time num" type="time" value={settings.breakTime} onChange={(e) => set("breakTime", e.target.value)} aria-label="Break start time" />
            </div>
            <div className="row">
              <div className="label">
                <span>Lasts</span>
              </div>
              {num("breakTimeMinutes", 1, 240, "Daily break length in minutes")}
              <span className="unit">min</span>
            </div>
            <div className="row">
              <div className="label">
                <span>Remind me every</span>
                <small>Until you take the break, skip it, or working hours end.</small>
              </div>
              {num("breakReminderMinutes", 1, 120, "Break reminder interval in minutes")}
              <span className="unit">min</span>
            </div>
          </>
        )}
      </div>
      </section>

      <section className="section">
      <h2 className="section-title">Island</h2>
      <div className="group">
        <div className="row">
          <div className="label">
            <span>Show the island</span>
            <small>{ISLAND_MODES.find((m) => m.value === settings.islandMode)?.hint}</small>
          </div>
          <div className="seg" role="radiogroup" aria-label="Show the island">
            {ISLAND_MODES.map((m) => (
              <button key={m.value} role="radio" aria-checked={settings.islandMode === m.value} onClick={() => set("islandMode", m.value)}>
                {m.label}
              </button>
            ))}
          </div>
        </div>
        <div className="row">
          <div className="label">
            <span>Check-in shortcut</span>
            <small>Opens a check-in from any app.</small>
          </div>
          <HotkeyInput value={settings.checkinHotkey} onChange={(v) => set("checkinHotkey", v)} />
        </div>
        <div className="row">
          <div className="label">
            <span>Snooze for</span>
          </div>
          {num("snoozeMinutes", 1, 120, "Snooze length in minutes")}
          <span className="unit">min</span>
        </div>
        <div className="row">
          <div className="label">
            <span>Snooze an ignored check-in after</span>
            <small>Set to 0 to keep it open until you answer.</small>
          </div>
          {num("autoDismissSeconds", 0, 3600, "Auto-snooze after seconds")}
          <span className="unit">sec</span>
        </div>
        <div className="row">
          <div className="label">
            <span>Treat me as away after</span>
            <small>If you're idle when a block ends, it's saved as missed so you can fill it in later.</small>
          </div>
          {num("idleThresholdMinutes", 1, 120, "Away after minutes")}
          <span className="unit">min</span>
        </div>
        <div className="row">
          <div className="label">
            <span>Play a sound</span>
          </div>
          <Toggle checked={settings.playSound} onChange={(v) => set("playSound", v)} label="Play a sound" />
        </div>
      </div>
      </section>

      <section className="section">
      <h2 className="section-title">Appearance</h2>
      <div className="group">
        <div className="row">
          <div className="label">
            <span>Appearance</span>
            <small>The island stays black either way, so it blends into the notch.</small>
          </div>
          <div className="theme-pick" role="radiogroup" aria-label="Appearance">
            {THEMES.map((t) => (
              <button key={t.value} role="radio" aria-checked={settings.theme === t.value} onClick={() => set("theme", t.value)}>
                <span className="thumb" style={{ background: t.wall }}>
                  <span className="win" style={{ background: t.win }} />
                  <span className="bar" />
                </span>
                {t.label}
              </button>
            ))}
          </div>
        </div>
        <div className="row">
          <div className="label">
            <span>Accent colour</span>
          </div>
          <div className="swatches" role="radiogroup" aria-label="Accent colour">
            {ACCENTS.map(([c, name]) => (
              <button
                key={c}
                role="radio"
                className={`swatch ${c === "system" ? "multi" : ""}`}
                aria-checked={(settings.accent || "system").toUpperCase() === c.toUpperCase()}
                aria-label={name}
                title={name}
                style={c === "system" ? undefined : { background: c }}
                onClick={() => set("accent", c)}
              />
            ))}
          </div>
        </div>
        <div className="row">
          <div className="label">
            <span>Show in Dock</span>
            <small>Pomo Island lives in the menu bar. Turn this on to also keep it in the Dock.</small>
          </div>
          <Toggle checked={settings.showInDock} onChange={(v) => set("showInDock", v)} label="Show in Dock" />
        </div>
      </div>
      </section>

      <SyncSection toast={setToast} />
      <UpdateSection toast={setToast} />
      <p className="footnote">Changes are saved as you make them.</p>
      {toast}
    </div>
  );
}

const CODE_NAMES: Record<string, string> = {
  Space: "Space", Enter: "Enter", Backquote: "`", Minus: "-", Equal: "=", Comma: ",", Period: ".",
  Slash: "/", Semicolon: ";", Quote: "'", BracketLeft: "[", BracketRight: "]", Backslash: "\\",
};
const GLYPH: Record<string, string> = { CmdOrCtrl: "⌘", Ctrl: "⌃", Alt: "⌥", Shift: "⇧", Space: "Space" };

function HotkeyInput({ value, onChange }: { value: string; onChange: (v: string) => void }) {
  const [rec, setRec] = useState(false);
  const parts = value ? value.split("+") : [];
  return (
    <div style={{ display: "flex", gap: 6, alignItems: "center" }}>
      <button
        className="btn"
        style={{ minWidth: 120, justifyContent: "center", gap: 3 }}
        aria-label={rec ? "Press the new shortcut" : `Shortcut ${value || "none"}. Click to change`}
        onClick={() => setRec(true)}
        onBlur={() => setRec(false)}
        onKeyDown={(e) => {
          if (!rec) return;
          e.preventDefault();
          if (e.key === "Escape") return setRec(false);
          let key: string | undefined;
          if (/^Key[A-Z]$/.test(e.code)) key = e.code.slice(3);
          else if (/^Digit\d$/.test(e.code)) key = e.code.slice(5);
          else if (/^F\d{1,2}$/.test(e.code)) key = e.code;
          else key = CODE_NAMES[e.code];
          const mods = [e.metaKey && "CmdOrCtrl", e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift"].filter(Boolean) as string[];
          if (!key || mods.length === 0) return; // wait for a full combination
          onChange([...mods, key].join("+"));
          setRec(false);
        }}
      >
        {rec ? "Press keys" : parts.length ? parts.map((p) => <kbd key={p}>{GLYPH[p] ?? p}</kbd>) : "None"}
      </button>
      {value && !rec && (
        <button className="btn plain" onClick={() => onChange("")}>
          Clear
        </button>
      )}
    </div>
  );
}
