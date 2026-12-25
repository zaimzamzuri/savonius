// The stream of everything that happens. It keeps, for every run that is at work, what is not stored yet: the words
// that were just written, the tools that are running, the tasks of a team.

import { useSyncExternalStore } from "react";
import { Problem, lines, send } from "./api";
import { store, touch } from "./data";
import type { ExecutionStatus, LiveEvent, Run, RunStatus, Stored, TaskStatus } from "./types";
import { isActive } from "./words";

export type Connection = "opening" | "open" | "lost" | "stranger";
export const connection = store<Connection>("opening");
/** The desktop window was closed while something is at work. */
export const leaving = store(false);
/** A backup is brought back: the app closes itself and starts again. */
export const returning = store(false);
/** Counts how often the desktop window was closed while the app goes on. The page lives on then, where nobody sees it. */
export const behind = store(0);

export interface LiveRoute {
  id: string;
  provider: string;
  model: string;
  why: string;
}
export interface LiveStep {
  call: string;
  execution: string | null;
  name: string;
  summary: string;
  status: ExecutionStatus;
  task: string | null;
  ms: number | null;
  approval: string | null;
}
/** One text that is being written: the answer itself, or the work of one task. */
export interface Writing {
  text: string;
  /** Where the part begins that the present route writes. If it fails, only that part is thrown away. */
  from: number;
  thinking: number;
  route: LiveRoute | null;
  /** The number of the stored message this became. */
  stored: string | null;
}
export interface LiveTask extends Writing {
  id: string;
  title: string;
  status: TaskStatus;
}
export interface LiveRun {
  id: string;
  status: RunStatus;
  note: string;
  until: number | null;
  main: Writing;
  steps: LiveStep[];
  tasks: LiveTask[];
  failed: { route: string; kind: string; message: string }[];
  warnings: { code: string; message: string }[];
  error: { kind: string; message: string; advice: string } | null;
  done: boolean;
}

const writing = (): Writing => ({ text: "", from: 0, thinking: 0, route: null, stored: null });
const fresh = (id: string): LiveRun => ({
  id, status: "RUNNING", note: "", until: null, main: writing(), steps: [], tasks: [], failed: [], warnings: [], error: null, done: false,
});

const runs = new Map<string, LiveRun>();
const watchers = new Map<string, Set<() => void>>();
const changed = new Set<string>();
let frame = 0;

/** Words arrive faster than a screen can show them, so the window is told once for each picture. */
function tell(id: string) {
  changed.add(id);
  if (frame) return;
  const now = () => {
    frame = 0;
    const ids = [...changed];
    changed.clear();
    for (const run of ids) watchers.get(run)?.forEach((w) => w());
  };
  frame = document.hidden ? window.setTimeout(now, 250) : requestAnimationFrame(now);
}

function write(w: Writing, e: LiveEvent): Writing {
  switch (e.type) {
    case "message_started":
      return { ...writing(), route: w.route };
    case "route_selected":
      return { ...w, from: w.text.length, stored: null, route: { id: e.route_id, provider: e.provider, model: e.model, why: e.why } };
    case "route_failed":
      return { ...w, text: w.text.slice(0, w.from) };
    case "text_delta":
      return { ...w, text: w.text + e.text };
    case "thinking":
      return { ...w, thinking: w.thinking + e.chars };
    case "message_completed":
      return { ...w, stored: e.message_id };
    default:
      return w;
  }
}

function step(run: LiveRun, e: LiveEvent): LiveStep[] {
  const change = (call: string, to: Partial<LiveStep>, name = "") => {
    const task = e.task_id ?? null;
    const found = run.steps.some((s) => s.call === call && s.task === task);
    const made: LiveStep = { call, execution: null, name, summary: "", status: "REQUESTED", task, ms: null, approval: null };
    return (found ? run.steps : [...run.steps, made]).map((s) => (s.call === call && s.task === task ? { ...s, ...to } : s));
  };
  switch (e.type) {
    case "tool_call_started":
      return change(e.call_id, {}, e.name);
    case "tool_execution_started":
      return change(e.call_id, { execution: e.execution_id, name: e.name, summary: e.summary, status: "RUNNING" }, e.name);
    case "tool_execution_completed":
      return change(e.call_id, { execution: e.execution_id, name: e.name, summary: e.summary, status: e.status, ms: e.duration_ms, approval: null }, e.name);
    case "approval_requested":
      return run.steps.map((s) => (s.execution && s.execution === e.execution_id ? { ...s, status: "APPROVAL_PENDING", approval: e.approval_id } : s));
    case "approval_resolved":
      return run.steps.map((s) => (s.approval === e.approval_id ? { ...s, status: "RUNNING", approval: null } : s));
    default:
      return run.steps;
  }
}

/** Exported for the tests. */
export function apply(old: LiveRun, e: LiveEvent): LiveRun {
  const run = { ...old };
  if (e.task_id) {
    const id = e.task_id;
    const known = run.tasks.find((t) => t.id === id);
    const task: LiveTask = known ?? { id, title: "", status: "QUEUED", ...writing() };
    let next: LiveTask = { ...task, ...write(task, e) };
    if (e.type === "task_changed") next = { ...next, title: e.title, status: e.status };
    run.tasks = known ? run.tasks.map((t) => (t.id === id ? next : t)) : [...run.tasks, next];
  } else {
    run.main = write(run.main, e);
  }
  run.steps = step(run, e);
  switch (e.type) {
    case "run_started":
      return { ...fresh(run.id) };
    case "run_changed":
      return { ...run, status: e.status, note: e.note, until: e.until };
    case "waiting":
      return { ...run, note: e.reason, until: e.until };
    case "loading":
      return { ...run, note: e.reason, until: null };
    case "route_selected":
      return { ...run, note: "", until: null };
    case "route_failed":
      return { ...run, failed: [...run.failed, { route: e.route_id, kind: e.kind, message: e.message }] };
    case "warning":
      return { ...run, warnings: [...run.warnings, { code: e.code, message: e.message }] };
    case "error":
      return { ...run, error: { kind: e.kind, message: e.message, advice: e.advice } };
    case "run_completed":
      return { ...run, status: e.status, done: true, note: "", until: null };
    case "run_cancelled":
      return { ...run, status: "CANCELLED", done: true, note: "", until: null };
    default:
      return run;
  }
}

/** What was just written or done and is not among the stored messages yet. When both sides know that a run is over, everything
    is stored: what is missing then was taken back, and must not come again. */
export function unstored(run: Run | undefined, live: LiveRun | undefined, replies: Stored[]): { writing: string; running: LiveStep[] } {
  if (!live || (live.done && !isActive(run?.status))) return { writing: "", running: [] };
  const calls = new Set(replies.flatMap((r) => r.tool_calls?.map((c) => c.id) ?? []));
  const known = replies.some((r) => r.id === live.main.stored);
  return { writing: known ? "" : live.main.text, running: live.steps.filter((s) => !s.task && !calls.has(s.call)) };
}

/** Only passes by. Nothing that is stored changes with it. */
const WORDS = new Set(["text_delta", "thinking", "tool_argument_delta", "tool_call_started"]);

function handle(e: LiveEvent) {
  if (e.type === "changed") {
    if (e.what === "leaving") leaving.set(true);
    else if (e.what === "away") behind.set((n) => n + 1);
    else touch(e.what);
    return;
  }
  if (!e.run_id) return;
  const run = apply(runs.get(e.run_id) ?? fresh(e.run_id), e);
  runs.set(e.run_id, run);
  if (!e.task_id) followers.get(e.run_id)?.forEach((f) => f(run, e.type));
  tell(e.run_id);
  if (!WORDS.has(e.type)) touch(`run:${e.run_id}`);
  if (e.type === "approval_requested" || e.type === "approval_resolved") touch("approvals");
  if (e.type === "run_completed" || e.type === "run_cancelled" || e.type === "run_changed" || e.type === "run_started") touch("runs");
  if (e.type === "usage_reported" || e.type === "route_failed") touch("usage");
  if (runs.size > 60) for (const [id, r] of runs) if (r.done && !watchers.get(id)?.size) runs.delete(id);
}

type Follower = (run: LiveRun, event: string | null) => void;
const followers = new Map<string, Set<Follower>>();
/** For somebody who must not miss anything that is written, and not only see how it stands now and then. */
export function follow(id: string, tell: Follower): () => void {
  const all = followers.get(id) ?? new Set();
  followers.set(id, all.add(tell));
  const now = runs.get(id);
  if (now) tell(now, null);
  return () => {
    all.delete(tell);
    if (!all.size && followers.get(id) === all) followers.delete(id);
  };
}

export function useRun(id: string | null | undefined): LiveRun | undefined {
  return useSyncExternalStore(
    (w) => {
      if (!id) return () => {};
      const all = watchers.get(id) ?? new Set();
      watchers.set(id, all.add(w));
      return () => all.delete(w);
    },
    () => (id ? runs.get(id) : undefined),
  );
}

// A browser opens at most six lines to one address, and every window of the app holds one. So a window that nobody sees
// gives its line back after a minute, and a page that the browser keeps for the Back button does it at once.
let line = new AbortController();
let resting = 0;
// The browser says "hidden" only after this event, so it is remembered here.
let away = false;
addEventListener("pagehide", () => {
  away = true;
  line.abort();
});
addEventListener("pageshow", () => (away = false));
/** Reasons to stay on the line although nobody sees the window: somebody speaks, or an answer is read aloud. */
const reasons = new Set<string>();
const rest = () => {
  clearTimeout(resting);
  if (document.hidden && !reasons.size) resting = window.setTimeout(() => line.abort(), 60_000);
};
document.addEventListener("visibilitychange", rest);
export function stay(reason: string, on: boolean) {
  if (reasons.has(reason) === on) return;
  if (on) reasons.add(reason);
  else reasons.delete(reason);
  rest();
}
const seen = () =>
  new Promise<void>((go) => {
    const look = () => {
      if (away || document.hidden) return;
      document.removeEventListener("visibilitychange", look);
      removeEventListener("pageshow", look);
      go();
    };
    document.addEventListener("visibilitychange", look);
    addEventListener("pageshow", look);
    look();
  });

let last = 0;
export async function listen() {
  let pause = 300;
  for (;;) {
    line = new AbortController();
    try {
      const path = last ? `/events?after=${last}` : "/events?running=true";
      for await (const { event, data } of lines(await send("GET", path, undefined, line.signal))) {
        if (event === "hello") {
          const hello = data as { last: number; reset: boolean };
          if (hello.reset || connection.get() === "lost") touch("*");
          if (hello.reset) {
            followers.forEach((all, id) => all.forEach((f) => f({ ...fresh(id), done: true }, null)));
            runs.clear();
            watchers.forEach((w) => w.forEach((f) => f()));
          }
          last = Math.max(last, hello.last);
          connection.set("open");
          pause = 300;
        } else {
          const e = data as LiveEvent;
          if (e.id) last = e.id;
          handle(e);
        }
      }
    } catch (e) {
      if (e instanceof Problem && e.status === 401) return connection.set("stranger");
      // The engine was closed or the computer slept. It is tried again below.
    }
    if (line.signal.aborted) {
      // Nothing is missed: the next line begins after the last event that was seen.
      await seen();
      continue;
    }
    connection.set("lost");
    await new Promise((r) => setTimeout(r, pause));
    pause = Math.min(pause * 1.6, 5000);
  }
}
