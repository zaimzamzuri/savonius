// The engine's names for things, in words for people.

import type { Tone } from "../ui";
import type { ExecutionStatus, Level, RunStatus, TaskStatus, Window } from "./types";
import { brief, plural } from "./format";

type Word = [string, Tone];

const RUN: Record<RunStatus, Word> = {
  CREATED: ["Starting", "accent"],
  PLANNING: ["Making a plan", "accent"],
  RUNNING: ["At work", "accent"],
  PAUSED: ["Paused", "plain"],
  WAITING_FOR_APPROVAL: ["Needs your answer", "warn"],
  WAITING_FOR_QUOTA: ["Waiting for allowance", "warn"],
  WAITING_FOR_ANSWER: ["Take it to a website", "warn"],
  INTERRUPTED: ["Interrupted", "warn"],
  COMPLETED: ["Done", "good"],
  PARTIALLY_COMPLETED: ["Partly done", "warn"],
  FAILED: ["Failed", "bad"],
  CANCELLED: ["Stopped", "plain"],
};
const TASK: Record<TaskStatus, Word> = {
  CREATED: ["Not started", "plain"],
  PLANNED: ["Planned", "plain"],
  QUEUED: ["Next", "plain"],
  RUNNING: ["At work", "accent"],
  WAITING_FOR_TOOL: ["Using a tool", "accent"],
  WAITING_FOR_APPROVAL: ["Needs your answer", "warn"],
  WAITING_FOR_QUOTA: ["Waiting for allowance", "warn"],
  VALIDATING: ["Being checked", "accent"],
  BLOCKED: ["Blocked", "warn"],
  COMPLETED: ["Done", "good"],
  PARTIALLY_COMPLETED: ["Partly done", "warn"],
  FAILED: ["Failed", "bad"],
  CANCELLED: ["Stopped", "plain"],
};
const EXECUTION: Record<ExecutionStatus, Word> = {
  REQUESTED: ["Asked for", "plain"],
  APPROVAL_PENDING: ["Needs your answer", "warn"],
  APPROVED: ["Allowed", "accent"],
  RUNNING: ["Running", "accent"],
  SUCCEEDED: ["Done", "good"],
  FAILED: ["Failed", "bad"],
  DENIED: ["Not allowed", "warn"],
  CANCELLED: ["Stopped", "plain"],
  OUTCOME_UNKNOWN: ["Outcome not known", "warn"],
};
const unknown = (s: string): Word => [s.toLowerCase().replaceAll("_", " "), "plain"];
export const runWord = (s: RunStatus) => RUN[s] ?? unknown(s);
export const taskWord = (s: TaskStatus) => TASK[s] ?? unknown(s);
export const executionWord = (s: ExecutionStatus) => EXECUTION[s] ?? unknown(s);

export const isActive = (s: RunStatus | null | undefined) =>
  s === "CREATED" || s === "PLANNING" || s === "RUNNING" || s === "WAITING_FOR_APPROVAL";
export const isFinal = (s: RunStatus) => s === "COMPLETED" || s === "PARTIALLY_COMPLETED" || s === "FAILED" || s === "CANCELLED";
export const canResume = (s: RunStatus) =>
  s === "PAUSED" || s === "INTERRUPTED" || s === "FAILED" || s === "PARTIALLY_COMPLETED" || s === "WAITING_FOR_QUOTA";
export const taskActive = (s: TaskStatus) =>
  s === "RUNNING" || s === "WAITING_FOR_TOOL" || s === "WAITING_FOR_APPROVAL" || s === "WAITING_FOR_QUOTA" || s === "VALIDATING";

const WINDOWS: Record<string, string> = {
  second: "a second", minute: "a minute", hour: "an hour", day: "a day", week: "a week", month: "a month", total: "in total", in_flight: "at the same time",
};
const LONG: Record<string, string> = { s: "seconds", m: "minutes", h: "hours", d: "days" };
/** The engine writes "minute", "day" or "5h". */
export function windowWord(w: Window): string {
  const [, n, unit] = w.match(/^(\d+)([smhd])$/) ?? [];
  return WINDOWS[w] ?? (unit ? `in ${n} ${LONG[unit]}` : w);
}
/** A limit that fills up again by itself within the hour. */
export const isShort = (w: Window) => ["in_flight", "second", "minute", "hour"].includes(w) || /^\d+[sm]$/.test(w);
/** "requests a day" */
export const unitText = (l: { label: string; metric: string; window: Window }) => (l.metric === "concurrent" ? l.label : `${l.label} ${windowWord(l.window)}`);
/** "88 of 100 requests a day" */
export function levelText(l: Level): string {
  const what = unitText(l);
  if (l.limit === null) return `${brief(l.used)} used, ${what}. The provider does not say how many there are.`;
  return `${brief(Math.max(0, l.remaining ?? l.limit))} of ${brief(l.limit)} ${what}`;
}
export const sourceWord: Record<string, string> = {
  published_provider_default: "from the provider's documentation",
  account_api: "from your account",
  response_header: "from the provider's last answer",
  user: "set by you",
  assumed: "our careful guess, because the provider does not publish it",
};
export const purposeWord: Record<string, string> = {
  chat: "Answers",
  plan: "Plans",
  task: "Tasks",
  review: "Checks",
  opinion: "Opinions",
  answer: "Final answers",
  summary: "Summaries",
  test: "Connection tests",
  playground: "Playground",
  benchmark: "Benchmarks",
  api: "Other programs",
};
const ERRORS: Record<string, string> = {
  authentication_failed: "Key refused",
  local_model_failed: "Did not run on your computer",
  account_not_eligible: "Account not allowed",
  payment_required: "Wanted money",
  paid_route_blocked: "Stopped: could cost money",
  rate_limited: "Too many requests at once",
  quota_exhausted: "Allowance used up",
  context_too_long: "Text too long",
  unsupported_capability: "Cannot do this",
  invalid_request: "Request not accepted",
  model_not_found: "Model not there",
  provider_unavailable: "Provider had trouble",
  network_timeout: "No answer in time",
  stream_interrupted: "Broke off in the middle",
  invalid_tool_call: "Tool used wrongly",
  empty_answer: "Wrote nothing",
  refused: "Did not want to answer",
  cancelled: "Stopped",
  intervention_required: "Needs you at a website",
  unknown_provider_error: "Unknown trouble",
};
export const errorWord = (kind: string) => ERRORS[kind] ?? kind.replaceAll("_", " ");
export const tokens = (n: number) => plural(n, "token");

/** What a tool call is about, in one line: the file, the command, the address. */
export function gist(args: Record<string, unknown> | null | undefined): string {
  if (!args) return "";
  for (const key of ["words", "path", "command", "query", "pattern", "url", "expression", "sql", "task", "title", "name", "text", "message", "from", "question"]) {
    const v = args[key];
    if (typeof v === "string" && v.trim()) return v.trim().split("\n")[0].slice(0, 160);
    if (Array.isArray(v) && v.length) return v.map(String).join(" ").slice(0, 160);
  }
  // A tool of somebody else, with names the app does not know: every short value, and its name when there are several.
  const plain = Object.entries(args).filter(([, v]) => ["string", "number", "boolean"].includes(typeof v));
  const line = (v: unknown) => String(v).trim().split("\n")[0];
  return (plain.length === 1 ? line(plain[0][1]) : plain.map(([k, v]) => `${k}: ${line(v).slice(0, 60)}`).join(", ")).slice(0, 160);
}
/** Whom an address leads to. */
export function hostOf(address: string): string {
  try {
    return new URL(address).host;
  } catch {
    return "";
  }
}
export function parseArgs(text: string): Record<string, unknown> | null {
  try {
    const v: unknown = JSON.parse(text || "{}");
    return v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : null;
  } catch {
    return null;
  }
}
