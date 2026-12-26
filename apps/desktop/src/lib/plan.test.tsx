// Long work in the chat: its plan, how full the memory of the model is, and the way back.

import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { Preview, WentBack } from "../pages/chat/back";
import { PlanBar, PlanList } from "../pages/chat/plan";
import { AtHome, heldBy } from "../pages/chat/room";
import { StepLine } from "../pages/chat/steps";
import { turnsOf } from "../pages/chat/turn";
import { current, finished, planOf, stepsIn } from "./plan";
import type { Conversation, Model, Note, OpenConversation, Run, Step, Stored, Usage, WayBack } from "./types";

const calls = (...all: [string, unknown][]) => ({ tool_calls: all.map(([name, args], i) => ({ id: `c${i}`, name, arguments: typeof args === "string" ? args : JSON.stringify(args) })) });
const PLAN = [{ text: "Read it", state: "done" }, { text: "Write it", state: "doing" }, { text: "Test it", state: "todo" }];

test("a plan is read however a model has written it", () => {
  expect(stepsIn({ steps: PLAN })).toEqual(PLAN);
  expect(stepsIn({ steps: JSON.stringify(PLAN) }), "as text").toEqual(PLAN);
  expect(stepsIn({ steps: [" Read it ", { text: "Write it" }, { text: "Test it", state: "later" }] }).map((s) => [s.text, s.state])).toEqual([["Read it", "todo"], ["Write it", "todo"], ["Test it", "todo"]]);
  for (const nothing of [null, {}, { steps: "no" }, { steps: [null, 3, {}, { text: " " }] }]) expect(stepsIn(nothing)).toEqual([]);
  expect([finished(stepsIn({ steps: PLAN })), current(stepsIn({ steps: PLAN }))?.text]).toEqual([1, "Write it"]);
  expect(current(stepsIn({ steps: ["Read it"] }))?.text, "it said nothing about where it is").toBe("Read it");
});

test("the plan is the one that was written last", () => {
  const newer = [PLAN[0], { ...PLAN[1], state: "done" }, PLAN[2]];
  expect(planOf([calls(["update_plan", { steps: PLAN }]), calls(["read_file", {}]), calls(["update_plan", { steps: newer }]), {}])).toEqual(newer);
  expect(planOf([calls(["update_plan", { steps: PLAN }]), calls(["update_plan", '{"steps": [{"te'])]), "a call that broke off changes nothing").toEqual(PLAN);
  expect(planOf([calls(["read_file", { steps: PLAN }])])).toEqual([]);
});

test("the plan shows where it is, and all of it on a click", () => {
  const steps = stepsIn({ steps: PLAN });
  const bar = renderToStaticMarkup(<PlanBar steps={steps} busy />);
  expect(bar).toContain("1 of 3 done");
  expect(bar).toContain("Write it");
  expect(bar).toContain('aria-expanded="false"');
  expect(renderToStaticMarkup(<PlanBar steps={steps.map((s) => ({ ...s, state: "done" }))} busy />)).toContain("Everything on the plan is done.");
  const list = renderToStaticMarkup(<PlanList steps={steps} />);
  for (const said of ['aria-label="done"', 'aria-label="at work on it"', 'aria-label="open"']) expect(list).toContain(said);
  expect(renderToStaticMarkup(<StepLine name="update_plan" args={{ steps: PLAN }} status="SUCCEEDED" />), "among the steps it is no JSON").toContain("1 of 3 steps done");
});

const said = (n: number, more: Partial<Stored> = {}): Stored => ({
  ...{ n, id: `m${n}`, conversation_id: "c", run_id: null, route_id: "cloud:a", route_label: "A", usage: null, status: "complete", simulated: false, created_at: n * 100, role: "assistant", parts: [{ type: "text", text: `${n}` }] },
  ...more,
});
const used = (input_tokens: number, output_tokens?: number): Usage => ({ input_tokens, output_tokens });
const models = [{ id: "cloud:a", name: "A", caps: { context_window: 100_000 } }, { id: "this-pc:b", name: "B", caps: { context_window: 8_000 } }, { id: "cloud:c", name: "C", caps: {} }] as unknown as Model[];

test("the memory is measured by what the last answer took", () => {
  const chat = [said(1, { role: "user" }), said(2, { usage: used(900, 100) }), said(3, { usage: used(5_000, 600) })];
  expect(heldBy(chat, models, null)).toMatchObject({ tokens: 5_600, most: 100_000, model: { name: "A" } });
  expect(heldBy(chat, models, "this-pc:b"), "the one that answers next").toMatchObject({ tokens: 5_600, most: 8_000 });
  expect(heldBy([...chat, said(4)], models, null)?.tokens, "one that does not tell is passed over").toBe(5_600);
  expect(heldBy(chat, models, "cloud:c"), "nobody knows how much it can hold").toBeNull();
  expect(heldBy([said(1), said(2, { simulated: true, usage: used(5, 5) })], models, null), "no numbers, no picture").toBeNull();
  expect(heldBy([], models, null)).toBeNull();
});

test("a chat that has to stay at home says so", () => {
  const show = (at_home: boolean) => renderToStaticMarkup(<AtHome c={{ id: "c", at_home } as Conversation} />);
  expect(show(false)).toBe("");
  expect(show(true)).toContain("Stays on your PCs");
});

const step = (more: Partial<Step> = {}): Step => ({
  ...{ id: "e", run_id: null, task_id: null, call_id: "x", tool: "go_back", status: "SUCCEEDED", summary: "Put back 3 files", error: null, duration_ms: 1 },
  ...{ changed_files: true, undone: false, redo: false, created_at: 250 },
  ...more,
});
const chat = (more: Partial<OpenConversation>): OpenConversation => ({
  ...{ conversation: { id: "c" } as Conversation, steps: [], pictures: [], made: [], learned: [], errand: null, web_chats: [], film: null, more: false },
  runs: [{ id: "r1" }, { id: "r2" }] as Run[],
  messages: [said(1, { role: "user", run_id: "r1" }), said(2, { run_id: "r1" }), said(3, { role: "user", run_id: "r2" }), said(4, { run_id: "r2" })],
  ...more,
});

test("what was learned stands below the answer it comes from", () => {
  const note = (id: string, run_id: string | null) => ({ id, run_id }) as Note;
  const turns = turnsOf(chat({ learned: [note("a", "r1"), note("b", "r2"), note("c", "gone"), note("d", null)] }));
  expect(turns.map((t) => t.learned.map((n) => n.id))).toEqual([["a"], ["b", "c", "d"]]);
  expect(turnsOf(chat({ messages: [], learned: [note("a", "r1")] })), "nothing is left of the chat").toEqual([]);
});

test("where the user went back stands at its place in time", () => {
  const names = (steps: Step[]) => steps.map((s) => s.id);
  const places = (steps: Step[], more = false) => turnsOf(chat({ steps, more })).flatMap((t) => [names(t.before), names(t.backs)]);
  const went = (id: string, created_at: number, more: Partial<Step> = {}) => step({ id, created_at, ...more });
  expect(places([went("a", 250), went("b", 500), went("w", 50, { tool: "write_file" })])).toEqual([[], ["a"], [], ["b"]]);
  expect(places([went("a", 50)]), "the first question was asked again").toEqual([["a"], [], [], []]);
  expect(places([went("a", 100)]), "in the same moment").toEqual([["a"], [], [], []]);
  expect(places([went("a", 50)], true), "what it belongs to is not shown").toEqual([[], [], [], []]);
  expect(places([went("a", 250), went("b", 260), went("c", 270)]), "only the last one counts").toEqual([[], ["c"], [], []]);
  const taken = [went("a", 250), went("b", 260), went("c", 270, { undone: true })];
  expect(places(taken), "and the one that can be brought back next").toEqual([[], ["b", "c"], [], []]);
});

test("going back can be taken back, and that as well", () => {
  const show = (more: Partial<Step> = {}) => renderToStaticMarkup(<WentBack s={step(more)} />);
  expect(show()).toContain("You went back: put back 3 files");
  expect(show()).toContain("Bring the newer files back");
  const again = show({ undone: true, redo: true });
  expect(again).toContain("Put back 3 files, then you brought the newer ones back");
  expect(again).toContain("Go back again");
  expect(again).not.toContain("Bring the newer files back");
  const failed = show({ status: "FAILED", error: "The disk is full." });
  expect(failed).toContain("The disk is full.");
  expect(failed).not.toContain("<button");
});

test("before going back the user sees what becomes of every file, and what stays done", () => {
  const file = (path: string, more: Partial<WayBack["files"][number]> = {}) => ({ path, kind: "changed" as const, others: false, lost: false, ...more });
  const back: WayBack = {
    messages: 4,
    files: [file("old.txt"), file("made.txt", { kind: "gone" }), file("deleted.txt", { kind: "new" }), file("yours.txt", { others: true }), file("big.bin", { lost: true })],
    stays: [{ what: "Ran npm publish", unseen: true }, { what: "Sent a request to example.com", unseen: false }],
  };
  const show = (b: WayBack, wish = {}) => renderToStaticMarkup(<Preview back={b} wish={{ files: true, others: false, chat: true, ...wish }} onWish={() => {}} />);
  const all = show(back);
  for (const part of ["as it was then", "is taken away", "comes back", "cannot be put back", "Also 1 file that somebody else has changed", "The chat, 4 messages", "Ran npm publish", "nobody has seen which"]) expect(all).toContain(part);
  expect(all.match(/checked=""/g), "the files and the chat, and not what somebody else has written").toHaveLength(2);
  const talk = show({ messages: 1, files: [], stays: [] });
  expect(talk).not.toContain("Files,");
  expect(talk).not.toContain("stays done");
  expect(show({ ...back, stays: Array.from({ length: 15 }, (_, i) => ({ what: `Step ${i}.`, unseen: false })) })).toContain("and 3 more");
});
