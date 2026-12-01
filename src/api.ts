import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";

// ---------- types (mirror src-tauri/src/models.rs) ----------

export type Theme = "system" | "light" | "dark";
export type IslandMode = "hover" | "always" | "checkins";

export interface Settings {
  launchAtLogin: boolean;
  activeDays: number[];
  workStart: string;
  workEnd: string;
  autoStartOnSchedule: boolean;
  stopOutsideHours: boolean;
  workMinutes: number;
  shortBreakMinutes: number;
  longBreakMinutes: number;
  cyclesBeforeLongBreak: number;
  autoStartBreaks: boolean;
  autoStartWork: boolean;
  pauseOnSleep: boolean;
  breakTimeEnabled: boolean;
  breakTime: string;
  breakTimeMinutes: number;
  breakReminderMinutes: number;
  snoozeMinutes: number;
  autoDismissSeconds: number;
  idleThresholdMinutes: number;
  checkinHotkey: string;
  playSound: boolean;
  islandMode: IslandMode;
  showInDock: boolean;
  theme: Theme;
  accent: string;
  onboarded: boolean;
}

export type QuestionType =
  | "task"
  | "short_text"
  | "long_text"
  | "number"
  | "rating"
  | "single_select"
  | "multi_select"
  | "yes_no"
  | "tags";

export const QUESTION_TYPES: { value: QuestionType; label: string }[] = [
  { value: "task", label: "Task picker" },
  { value: "short_text", label: "Short text" },
  { value: "long_text", label: "Long text" },
  { value: "rating", label: "Rating scale" },
  { value: "number", label: "Number" },
  { value: "single_select", label: "Single choice" },
  { value: "multi_select", label: "Multiple choice" },
  { value: "yes_no", label: "Yes / No" },
  { value: "tags", label: "Tags" },
];

export interface QuestionOptions {
  placeholder?: string;
  choices?: string[];
  min?: number;
  max?: number;
  lowLabel?: string;
  highLabel?: string;
}

export type ConditionOp = "eq" | "neq" | "lte" | "gte" | "answered";
export interface Condition {
  questionId: number;
  op: ConditionOp;
  value?: unknown;
}

export interface Question {
  id: number;
  label: string;
  type: QuestionType;
  required: boolean;
  options: QuestionOptions;
  condition: Condition | null;
  position: number;
  archived: boolean;
  version: number;
}

export interface Task {
  id: number;
  title: string;
  source: string;
  jiraKey: string | null;
  lastUsedAt: string | null;
}

export interface Answer {
  questionId: number;
  label: string;
  type: QuestionType;
  value: unknown;
}

export interface Checkin {
  id: number;
  sessionId: number | null;
  startedAt: string;
  endedAt: string;
  taskId: number | null;
  taskTitle: string | null;
  answers: Answer[];
  missed: boolean;
  createdAt: string;
}

export interface PendingCheckin {
  sessionId: number | null;
  startedAt: string;
  endedAt: string;
  manual: boolean;
}

export type Phase = "idle" | "work" | "shortBreak" | "longBreak";

export interface Snapshot {
  phase: Phase;
  paused: boolean;
  remaining: number;
  duration: number;
  cycle: number;
  cyclesBeforeLongBreak: number;
  currentTask: string | null;
  hasPending: boolean;
  /** On a break, or one is waiting to be started. */
  onBreak: boolean;
  /** The running break is the daily one. */
  dailyBreak: boolean;
  /** The daily break has started and hasn't been taken. */
  breakDue: boolean;
  withinSchedule: boolean;
  away: boolean;
}

export interface Notice {
  kind: "breakTime" | "breakReady" | "breakOver" | "welcomeBack" | "dayDone" | "tempoSent" | "tempoFailed";
  title: string;
  body: string;
  /** YYYY-MM-DD, on Tempo notices */
  day?: string;
}

export interface Geometry {
  hasNotch: boolean;
  notchWidth: number;
  topInset: number;
  screenWidth: number;
}

export type AnswerMap = Record<number, unknown>;

export interface IntegrationStatus {
  jiraSite: string;
  jiraEmail: string;
  displayName: string;
  jql: string;
  jiraConnected: boolean;
  tempoConnected: boolean;
  issueCount: number;
  issuesSyncedAt: string | null;
  autoSend: boolean;
}

export type SyncStatus = "new" | "synced" | "changed" | "noIssue" | "removed";
export interface SyncEntry {
  taskId: number;
  title: string;
  jiraKey: string | null;
  seconds: number;
  startTime: string;
  blocks: number;
  description: string;
  sourceDesc: string;
  status: SyncStatus;
  tempoId: string | null;
}

export interface PushResult {
  created: number;
  updated: number;
  deleted: number;
  unchanged: number;
  failed: { title: string; error: string }[];
}

export interface UpdateStatus {
  version: string;
  /** A newer version that can be installed. */
  available: string | null;
}

// ---------- commands ----------

export const api = {
  getSettings: () => invoke<Settings>("get_settings"),
  saveSettings: (settings: Settings) => invoke<Settings>("save_settings", { settings }),

  listQuestions: (includeArchived = false) =>
    invoke<Question[]>("list_questions", { includeArchived }),
  saveQuestion: (question: Partial<Question>) => invoke<Question>("save_question", { question }),
  deleteQuestion: (id: number) => invoke<void>("delete_question", { id }),
  reorderQuestions: (ids: number[]) => invoke<void>("reorder_questions", { ids }),
  listTasks: () => invoke<Task[]>("list_tasks"),
  currentTask: () => invoke<Task | null>("current_task"),

  snapshot: () => invoke<Snapshot>("timer_snapshot"),
  start: (kind: "work" | "break" | "long_break" = "work") => invoke<void>("timer_start", { kind }),
  pause: () => invoke<void>("timer_pause"),
  resume: () => invoke<void>("timer_resume"),
  skip: () => invoke<void>("timer_skip"),
  skipBreak: () => invoke<void>("timer_skip_break"),
  takeDailyBreak: () => invoke<void>("break_take"),
  deferDailyBreak: () => invoke<void>("break_defer"),
  dismissDailyBreak: () => invoke<void>("break_dismiss"),
  stop: () => invoke<void>("timer_stop"),

  checkinNow: () => invoke<void>("checkin_now"),
  pendingCheckin: () => invoke<PendingCheckin | null>("pending_checkin"),
  submitCheckin: (answers: AnswerMap) =>
    invoke<number>("submit_checkin", { answers: toAnswerIn(answers) }),
  skipCheckin: () => invoke<void>("skip_checkin"),
  snoozeCheckin: () => invoke<void>("snooze_checkin"),

  listCheckins: (from: string, to: string) => invoke<Checkin[]>("list_checkins", { from, to }),
  updateCheckin: (id: number, startedAt: string, endedAt: string, answers: AnswerMap) =>
    invoke<void>("update_checkin", { id, startedAt, endedAt, answers: toAnswerIn(answers) }),
  deleteCheckin: (id: number) => invoke<void>("delete_checkin", { id }),
  exportData: (format: "csv" | "json", from: string, to: string) =>
    invoke<string>("export_data", { format, from, to }),

  islandGeometry: () => invoke<Geometry>("island_geometry"),
  islandLayout: (width: number, height: number, focus = false) =>
    invoke<void>("island_layout", { width, height, focus }),
  islandHide: () => invoke<void>("island_hide"),
  islandReleaseFocus: () => invoke<void>("island_release_focus"),
  openMain: (section?: string) => invoke<void>("open_main", { section }),

  integrationStatus: () => invoke<IntegrationStatus>("integration_status"),
  jiraConnect: (site: string, email: string, token: string, jql?: string) =>
    invoke<IntegrationStatus>("jira_connect", { site, email, token, jql }),
  jiraRefresh: () => invoke<IntegrationStatus>("jira_refresh"),
  tempoConnect: (token: string) => invoke<IntegrationStatus>("tempo_connect", { token }),
  disconnect: (service: "jira" | "tempo") => invoke<IntegrationStatus>("integration_disconnect", { service }),
  syncPreview: (day: string) => invoke<SyncEntry[]>("sync_preview", { day }),
  syncPush: (day: string, entries: { taskId: number; description?: string }[]) =>
    invoke<PushResult>("sync_push", { day, entries }),
  setAutoSend: (on: boolean) => invoke<IntegrationStatus>("set_auto_send", { on }),
  openLink: (which: "jira-token" | "tempo-token" | "tempo-timesheet") => invoke<void>("open_link", { which }),

  updateStatus: () => invoke<UpdateStatus>("update_status"),
  updateCheck: () => invoke<UpdateStatus>("update_check"),
  updateInstall: () => invoke<void>("update_install"),
};

function toAnswerIn(answers: AnswerMap) {
  return Object.entries(answers)
    .filter(([, v]) => v !== undefined)
    .map(([id, value]) => ({ questionId: Number(id), value: value ?? null }));
}

// ---------- hooks ----------

export function useEvent<T>(name: string, handler: (payload: T) => void, deps: unknown[] = []) {
  useEffect(() => {
    let un: UnlistenFn | undefined;
    let alive = true;
    listen<T>(name, (e) => handler(e.payload)).then((u) => {
      if (alive) un = u;
      else u();
    });
    return () => {
      alive = false;
      un?.();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, deps);
}

export function useSnapshot() {
  const [snap, setSnap] = useState<Snapshot | null>(null);
  useEffect(() => {
    api.snapshot().then(setSnap);
  }, []);
  useEvent<Snapshot>("timer:tick", setSnap);
  return snap;
}

export function useSettings() {
  const [settings, setSettings] = useState<Settings | null>(null);
  useEffect(() => {
    api.getSettings().then(setSettings);
  }, []);
  useEvent<Settings>("settings:changed", setSettings);
  return [settings, setSettings] as const;
}

export function useQuestions(includeArchived = false) {
  const [qs, setQs] = useState<Question[]>([]);
  const reload = () => api.listQuestions(includeArchived).then(setQs);
  useEffect(() => {
    reload();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [includeArchived]);
  useEvent("questions:changed", reload, [includeArchived]);
  return [qs, reload] as const;
}

export function useIntegration() {
  const [s, setS] = useState<IntegrationStatus | null>(null);
  useEffect(() => {
    api.integrationStatus().then(setS);
  }, []);
  useEvent<IntegrationStatus>("integration:changed", setS);
  return [s, setS] as const;
}

export function useUpdate() {
  const [s, setS] = useState<UpdateStatus | null>(null);
  useEffect(() => {
    api.updateStatus().then(setS);
  }, []);
  useEvent<UpdateStatus>("update:changed", setS);
  return s;
}

/** Tasks for the picker; refreshes when Jira issues are pulled in. */
export function useTasks(deps: unknown[] = []) {
  const [tasks, setTasks] = useState<Task[]>([]);
  const reload = () => api.listTasks().then(setTasks);
  useEffect(() => {
    reload();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, deps);
  useEvent("tasks:changed", reload);
  return tasks;
}

// ---------- helpers ----------

export const mmss = (s: number) =>
  `${String(Math.floor(s / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;

export const hhmm = (iso: string) =>
  new Date(iso).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", hourCycle: "h23" });

export const minutesBetween = (a: string, b: string) =>
  Math.max(0, Math.round((new Date(b).getTime() - new Date(a).getTime()) / 60000));

export const fmtDuration = (mins: number) => {
  const h = Math.floor(mins / 60);
  const m = mins % 60;
  return h ? `${h}h ${m.toString().padStart(2, "0")}m` : `${m}m`;
};

export const ymd = (d: Date) =>
  `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;

/** Should a question be shown, given the current answers? */
export function isVisible(q: Question, answers: AnswerMap): boolean {
  const c = q.condition;
  if (!c) return true;
  const v = answers[c.questionId];
  const empty = v === undefined || v === null || v === "" || (Array.isArray(v) && v.length === 0);
  switch (c.op) {
    case "answered":
      return !empty;
    case "eq":
      return !empty && String(v) === String(c.value);
    case "neq":
      return empty || String(v) !== String(c.value);
    case "lte":
      return !empty && Number(v) <= Number(c.value);
    case "gte":
      return !empty && Number(v) >= Number(c.value);
  }
}

export function isEmptyAnswer(v: unknown) {
  if (v === undefined || v === null || v === "") return true;
  if (Array.isArray(v)) return v.length === 0;
  if (typeof v === "object" && "title" in (v as object)) return !(v as { title: string }).title?.trim();
  return false;
}

export function answerText(v: unknown): string {
  if (v === null || v === undefined) return "";
  if (typeof v === "boolean") return v ? "Yes" : "No";
  if (Array.isArray(v)) return v.join(", ");
  if (typeof v === "object") return (v as { title?: string }).title ?? JSON.stringify(v);
  return String(v);
}
