// The plan that a model keeps for itself while it works, read out of its calls the same way as the engine does it.

import type { Stored } from "./types";
import { parseArgs } from "./words";

/** The tool with which a model writes it down. */
export const PLAN = "update_plan";
export interface PlanStep {
  text: string;
  state: "todo" | "doing" | "done";
}

export function stepsIn(args: Record<string, unknown> | null): PlanStep[] {
  let list = args?.steps;
  // Models with a loose hand send the list as text.
  if (typeof list === "string") list = parseArgs(`{"steps":${list}}`)?.steps;
  if (!Array.isArray(list)) return [];
  return list.flatMap((step: unknown): PlanStep[] => {
    const { text, state } = typeof step === "string" ? { text: step, state: "" } : ((step ?? {}) as { text?: unknown; state?: unknown });
    if (typeof text !== "string" || !text.trim()) return [];
    return [{ text: text.trim(), state: state === "done" || state === "doing" ? state : "todo" }];
  });
}

/** As it was written last. */
export function planOf(replies: Pick<Stored, "tool_calls">[]): PlanStep[] {
  const calls = replies.flatMap((r) => r.tool_calls ?? []).filter((c) => c.name === PLAN);
  for (const c of calls.reverse()) {
    const steps = stepsIn(parseArgs(c.arguments));
    if (steps.length) return steps;
  }
  return [];
}

export const finished = (steps: PlanStep[]) => steps.filter((s) => s.state === "done").length;
/** What it is at: the step it says it is doing, or the first one that is open. */
export const current = (steps: PlanStep[]) => steps.find((s) => s.state === "doing") ?? steps.find((s) => s.state === "todo");
