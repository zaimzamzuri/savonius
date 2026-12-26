// What the window says about jobs that start by themselves, and what it sends when one is planned.

import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { Question } from "../pages/chat/turn";
import { JobLine, Needs } from "../pages/planned";
import { type Form, formOf, isElsewhere, pcTime, startText, tomorrow, whenOf, whenText, whyText } from "./planned";
import type { PlannedBy, PlannedJob, Run, State, Stored, When } from "./types";

/** "08:00" the way this device writes it. */
const at = (h: number, m = 0) => new Intl.DateTimeFormat(navigator.language, { hour: "numeric", minute: "2-digit" }).format(new Date(2000, 0, 1, h, m));

test("a plan is said in words", () => {
  const all: [When, string][] = [
    [{ kind: "week", days: [], times: ["08:00"] }, `Every day at ${at(8)}`],
    [{ kind: "week", days: [1, 2, 3, 4, 5], times: ["17:30", "08:00"] }, `Monday to Friday at ${at(8)} and ${at(17, 30)}`],
    [{ kind: "week", days: [7], times: ["10:00"] }, `Every Sunday at ${at(10)}`],
    [{ kind: "week", days: [6, 1, 3], times: ["09:00"] }, `On Monday, Wednesday and Saturday at ${at(9)}`],
    [{ kind: "month", day: 1, times: ["07:00"] }, `On day 1 of every month at ${at(7)}`],
    [{ kind: "month", day: 30, times: ["07:00"] }, `On day 30, or the last day, of every month at ${at(7)}`],
    [{ kind: "month", day: 31, times: ["07:00"] }, `On the last day of every month at ${at(7)}`],
    [{ kind: "every", minutes: 1 }, "Every minute"],
    [{ kind: "every", minutes: 90 }, "Every 90 minutes"],
    [{ kind: "every", minutes: 60 }, "Every hour"],
    [{ kind: "every", minutes: 1440 }, "Every 24 hours"],
    [{ kind: "every", minutes: 4320 }, "Every 3 days"],
    [{ kind: "files", pattern: "", calm: 30 }, "When files change"],
    [{ kind: "files", pattern: "src/**/*.rs", calm: 30 }, "When files like src/**/*.rs change"],
    [{ kind: "allowance", account: null }, "When a free allowance is back"],
    [{ kind: "allowance", account: "a1" }, "When the free allowance at Groq is back"],
    [{ kind: "allowance", account: "a2" }, "When the free allowance at a service that is gone is back"],
  ];
  for (const [when, text] of all) expect(whenText(when, (id) => (id === "a1" ? "Groq" : undefined))).toBe(text);
  expect(whenText({ kind: "once", at: "2031-01-05T08:00" })).toMatch(/^Once, .*2031/);
});

test("times are those of the clock on the PC, wherever the window is", () => {
  const t = Date.UTC(2099, 0, 4, 0, 0);
  expect(isElsewhere("Asia/Kuala_Lumpur", "Europe/Berlin")).toBe(true);
  expect(startText(t, "Asia/Kuala_Lumpur", "Europe/Berlin")).toMatch(/Sun.*4.*2099.*8:00/);
  expect(isElsewhere("Europe/Berlin", "Europe/Berlin") || isElsewhere(null, "Europe/Berlin")).toBe(false);
  expect(startText(Date.now(), null)).toBe(`today, ${pcTime(Date.now(), null)}`);
  // A zone that the browser does not know does not break the page.
  expect(startText(t, "Mars/Olympus", "Europe/Berlin")).toBe(startText(t, null, "Europe/Berlin"));
});

test("what was planned comes back into the form as it was", () => {
  const all: When[] = [
    { kind: "once", at: "2031-01-05T08:00" },
    { kind: "week", days: [1, 5], times: ["08:00", "17:30"] },
    { kind: "month", day: 31, times: ["07:00"] },
    { kind: "every", minutes: 45 },
    { kind: "every", minutes: 180 },
    { kind: "every", minutes: 2880 },
    { kind: "files", pattern: "*.md", calm: 60 },
    { kind: "allowance", account: "a1" },
    { kind: "allowance", account: null },
  ];
  for (const when of all) expect(whenOf(formOf(when))).toEqual(when);
  expect(formOf({ kind: "every", minutes: 180 })).toMatchObject({ amount: "3", unit: "60" });
  expect(whenOf(formOf())).toEqual({ kind: "week", days: [], times: ["08:00"] });
  const form = (more: Partial<Form>) => whenOf({ ...formOf(), ...more });
  expect(form({ days: [7, 6, 5, 4, 3, 2, 1] }), "all of them is every day").toMatchObject({ days: [] });
  expect(form({ times: ["", "09:00"] }), "a field that is still empty").toMatchObject({ times: ["09:00"] });
  expect(form({ kind: "every", amount: "1,5", unit: "60" })).toEqual({ kind: "every", minutes: 90 });
  expect(form({ kind: "month", day: "x" }), "the engine says what is wrong with it").toMatchObject({ day: 0 });
  expect(tomorrow(new Date(2026, 11, 31, 23, 59))).toBe("2027-01-01T08:00");
});

const run = (more: Partial<Run> = {}): Run => ({
  ...{ id: "r", conversation_id: "c", project_id: null, mode: "smart", status: "COMPLETED", objective: "x", options: {}, result: null, error: null },
  ...{ created_at: Date.now(), started_at: null, completed_at: null, updated_at: 0 },
  ...more,
});
const job = (more: Partial<PlannedJob> = {}): PlannedJob => ({
  ...{ id: "p", name: "News", text: "Say what is new", mode: "smart", project_id: null, route_id: null, when: { kind: "week", days: [], times: ["08:00"] } },
  ...{ look_only: true, make_up: true, same_chat: false, requests: 0, is_on: true, note: null, noted_at: null, conversation_id: null },
  ...{ created_at: 0, updated_at: 0, next: [Date.now() + 3_600_000], last: null },
  ...more,
});

test("a planned job shows when it starts next, what came of the last time, and why it did not start", () => {
  const show = (more: Partial<PlannedJob> = {}, zone: string | null = null) => renderToStaticMarkup(<JobLine job={job(more)} zone={zone} project="Shop" service={() => undefined} onEdit={() => {}} />);
  const new_ = show();
  for (const part of ["News", "Every day at", "· Shop", "Next: "]) expect(new_).toContain(part);
  expect(new_).not.toContain("Last:");
  expect(new_).not.toContain("may change things");
  expect(show({ look_only: false })).toContain("may change things");
  const done = show({ last: run() });
  expect(done).toMatch(/href="\/chat\/c"[^>]*>Done, /);
  // The last time is by the clock of the PC as well: it stands beside the next one.
  const [t, zone] = [Date.UTC(2020, 5, 1, 12, 0), Intl.DateTimeFormat().resolvedOptions().timeZone === "Pacific/Kiritimati" ? "Etc/GMT+11" : "Pacific/Kiritimati"];
  expect(show({ last: run({ created_at: t }) }, zone)).toContain(`Done, ${pcTime(t, zone)}`);
  const button = (html: string) => html.match(/<button[^>]*aria-label="Start it now"[^>]*>/)![0];
  expect(button(done)).not.toContain('disabled=""');
  const busy = show({ last: run({ status: "RUNNING" }) });
  expect(busy).toContain("At work");
  expect(button(busy)).toContain('disabled=""');
  const off = show({ is_on: false, next: [] });
  expect(off).toContain("Switched off");
  expect(off).not.toMatch(/checked=""/);
  expect(show({ note: "Left out today, 08:00: the app was not running then." })).toContain("the app was not running then");
  expect(show({ when: { kind: "files", pattern: "", calm: 30 }, next: [] })).toContain("Waiting for it");
});

test("whoever plans a job hears what would keep it from starting", () => {
  const show = (desktop: boolean, planned: number, stay: boolean, autostart: boolean) =>
    renderToStaticMarkup(<Needs state={{ desktop, planned, settings: { desktop: { stay, autostart } } } as State} />);
  const both = show(true, 1, false, false);
  for (const part of ["Keep going in the background", "Start together with Windows", "nothing starts any more"]) expect(both).toContain(part);
  const one = show(true, 1, true, false);
  expect(one).toContain("until you open it");
  expect(one).not.toContain("Keep going in the background");
  for (const quiet of [show(true, 1, true, true), show(true, 0, false, false), show(false, 1, false, false)]) expect(quiet).toBe("");
});

test("a question that the plan has asked says so, and keeps the user's words apart from what the app told with them", () => {
  const by: PlannedBy = { job: "p", name: "News", why: "files", look_only: true, again: false };
  const m = (...texts: string[]) => ({ id: "m", conversation_id: "c", n: 1, role: "user", parts: texts.map((text) => ({ type: "text", text })), created_at: 0 }) as unknown as Stored;
  const show = (m: Stored, by?: PlannedBy, from?: string) => renderToStaticMarkup(<Question m={m} by={by} from={from} busy={false} onAgain={async () => {}} onBack={() => {}} />);
  const planned = show(m("Look at it.", "\n\n[These files have changed]\n- a.txt"), by);
  expect(planned).toContain("Planned, and files have changed");
  expect(planned).toMatch(/whitespace-pre-wrap">Look at it\.<\/div>/);
  expect(planned).toMatch(/<details[\s\S]*- a\.txt/);
  const own = show(m("Look at it."));
  expect(own).not.toContain("Planned");
  expect(own).not.toContain("Handed in");
  expect(show(m("Look at it."), undefined, "Claude Code")).toContain("Handed in by Claude Code");
  expect(own).not.toContain("<details");
  expect((["time", "missed", "files", "allowance", "hand"] as const).map((why) => whyText({ ...by, why })).every((text) => text.length > 5)).toBe(true);
});
