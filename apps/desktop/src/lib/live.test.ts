import { expect, test } from "vitest";
import { type LiveRun, apply, unstored } from "./live";
import type { LiveEvent, Run, RunStatus, Stored } from "./types";

const start: LiveRun = {
  id: "r1", status: "RUNNING", note: "", until: null, main: { text: "", from: 0, thinking: 0, route: null, stored: null }, steps: [], tasks: [], failed: [], warnings: [], error: null, done: false,
};
const play = (...events: Record<string, unknown>[]) => events.reduce<LiveRun>((run, e) => apply(run, { id: 1, seq: 1, run_id: "r1", at: 0, ...e } as unknown as LiveEvent), start);
const route = (model: string) => ({ type: "route_selected", route_id: model, provider: "groq", model, why: "" });
const text = (t: string, more = {}) => ({ type: "text_delta", text: t, ...more });

test("a route that fails takes only its own words with it", () => {
  const run = play(route("a"), text("From a. "), route("b"), text("Half of b"), { type: "route_failed", route_id: "b", kind: "stream_interrupted", message: "cut" }, route("c"), text("From c."));
  expect(run.main.text).toBe("From a. From c.");
  expect(run.main.route?.model).toBe("c");
  expect(run.failed).toEqual([{ route: "b", kind: "stream_interrupted", message: "cut" }]);
});

test("the draft stays until the stored message is there", () => {
  const run = play(route("a"), text("Hello"), { type: "message_completed", message_id: "m1", finish: "stop" });
  expect(run.main).toMatchObject({ text: "Hello", stored: "m1" });
  expect(play(route("a"), text("Hello"), { type: "message_started", message_id: "m2" }).main).toMatchObject({ text: "", stored: null, route: { model: "a" } });
});

test("what the window saw itself is shown until it is stored, and never again after it was taken back", () => {
  const call = { type: "tool_call_started", call_id: "c1", name: "write_file" };
  const live = play(route("a"), call, text("Two kinds of tea."), { type: "message_completed", message_id: "m2", finish: "stop" });
  const run = (status: RunStatus) => ({ id: "r1", status }) as Run;
  const seen = (of: LiveRun, status: RunStatus, ...replies: unknown[]) => {
    const { writing, running } = unstored(run(status), of, replies as Stored[]);
    return [writing, running.length];
  };
  expect(seen(live, "RUNNING")).toEqual(["Two kinds of tea.", 1]);
  expect(seen(live, "RUNNING", { id: "m1", tool_calls: [{ id: "c1" }] })).toEqual(["Two kinds of tea.", 0]);
  expect(seen(live, "RUNNING", { id: "m2" })).toEqual(["", 1]);
  const over = apply(live, { id: 9, seq: 9, run_id: "r1", at: 0, type: "run_completed", status: "COMPLETED" } as unknown as LiveEvent);
  expect(seen(over, "RUNNING"), "its end is known, and what is stored was read before").toEqual(["Two kinds of tea.", 1]);
  expect(seen(over, "COMPLETED"), "somebody went back").toEqual(["", 0]);
  expect(unstored(undefined, undefined, [])).toEqual({ writing: "", running: [] });
});

test("the words of a task are not the answer", () => {
  const run = play(text("Answer"), text("Working", { task_id: "t1" }), { type: "task_changed", task_id: "t1", title: "Outline", status: "COMPLETED" });
  expect(run.main.text).toBe("Answer");
  expect(run.tasks).toMatchObject([{ id: "t1", title: "Outline", status: "COMPLETED", text: "Working" }]);
});

test("a tool goes from asked for to done, with the question in between", () => {
  const asked = play(
    { type: "tool_call_started", call_id: "c1", name: "write_file" },
    { type: "tool_execution_started", execution_id: "x1", call_id: "c1", name: "write_file", summary: "a.txt" },
    { type: "approval_requested", approval_id: "q1", execution_id: "x1", name: "write_file", summary: "a.txt" },
  );
  expect(asked.steps).toMatchObject([{ call: "c1", execution: "x1", status: "APPROVAL_PENDING", approval: "q1", summary: "a.txt" }]);
  const events = [{ type: "approval_resolved", approval_id: "q1", state: "approved" }, { type: "tool_execution_completed", execution_id: "x1", call_id: "c1", name: "write_file", status: "SUCCEEDED", summary: "a.txt", duration_ms: 12 }];
  const done = events.reduce((run, e) => apply(run, { id: 1, seq: 1, run_id: "r1", at: 0, ...e } as unknown as LiveEvent), asked);
  expect(done.steps).toMatchObject([{ status: "SUCCEEDED", approval: null, ms: 12 }]);
});

test("two agents may use the same number for a call", () => {
  const run = play({ type: "tool_call_started", call_id: "call_0", name: "read_file", task_id: "t1" }, { type: "tool_call_started", call_id: "call_0", name: "grep", task_id: "t2" });
  expect(run.steps.map((s) => [s.task, s.name])).toEqual([["t1", "read_file"], ["t2", "grep"]]);
});

test("a run that starts again begins with an empty page", () => {
  const run = play(text("old"), { type: "warning", code: "one_voice", message: "x" }, { type: "run_completed", status: "FAILED" }, { type: "run_started", mode: "smart", objective: "" });
  expect(run).toMatchObject({ done: false, status: "RUNNING", warnings: [], main: { text: "" } });
  expect(play({ type: "run_cancelled" })).toMatchObject({ done: true, status: "CANCELLED" });
});
