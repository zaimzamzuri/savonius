// What the window says about administrator rights, before and while a chat has them.

import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { ApprovalCard } from "../approvals";
import { About, RightsNote, useful } from "../pages/chat/admin";
import type { Approval, Project, State } from "./types";

const state = (admin: Partial<State["admin"]> = {}, tools: Partial<State["settings"]["tools"]> = {}) =>
  ({ admin: { here: "ask", on: [], asks: null, ...admin }, settings: { tools: { off: [], admin_ask: true, admin_minutes: 60, ...tools } } }) as unknown as State;
const project = (more: Partial<Project> = {}) => ({ permission_mode: "ASK_BEFORE_WRITE", settings: { off: [] }, ...more }) as unknown as Project;
const about = (s: State) => renderToStaticMarkup(<About state={s} id="a" done={() => {}} />);
const on = [{ conversation_id: "a", since: 0 }];

test("a command with administrator rights is shown with everything it runs", () => {
  const details = { admin: true, windows_asks: true, line: "cmd /c do.cmd", program: "C:\\Windows\\System32\\cmd.exe", folder: ".", runs: [{ path: "do.cmd", text: "net stop spooler", lines: 1, cut: false }, { path: "tool.exe", text: null, lines: 0, cut: false }] };
  const card = (more: object) =>
    renderToStaticMarkup(<ApprovalCard a={{ id: "q", tool: "run_as_admin", title: "Run a program as administrator", summary: "Run cmd /c do.cmd, with administrator rights", why: "With administrator rights it can change everything on this PC.", can_remember: false, subject: null, conversation_id: "a", details: { ...details, ...more } } as unknown as Approval} />);
  const first = card({});
  for (const part of ["C:\\Windows\\System32\\cmd.exe", "do.cmd", "net stop spooler", "tool.exe", "cannot be shown", "everything on this PC", "Allow, then Windows asks"]) expect(first).toContain(part);
  expect(first, "there is no yes that lasts").not.toContain("<select");
  expect(card({ windows_asks: false })).toContain(">Allow<");
  expect(first).toContain("(1 line)");
  const long = card({ runs: [{ path: "do.cmd", text: "a\n\n[… 9 characters left out here …]\n\nb", lines: 3_000, cut: true }] });
  expect(long, "nobody notices a gap in the middle of a long text").toContain("only its beginning and its end are shown");
  expect(long).toContain("(3,000 lines)");
});

test("the shield says when they end, and what the app cannot take back", () => {
  expect(about(state())).toContain("Switch on");
  expect(about(state())).toContain("after 60 minutes without use");
  expect(about(state({}, { admin_minutes: 0 }))).toContain("when you switch them off and when the app closes");
  expect(about(state({ asks: "a" }))).toContain("Windows is asking you");
  expect(about(state({ asks: "b" }))).toContain("Switch on");
  expect(about(state({ on }))).toContain("Switch off");
  const always = about(state({ here: "always" }));
  expect(always).toContain("started as administrator");
  expect(always).not.toContain("<button");
});

test("the note is there as long as the chat has them, and only in that chat", () => {
  const note = (s: State) => renderToStaticMarkup(<RightsNote state={s} id="a" />);
  expect(note(state({ on }))).toContain("Administrator rights are on for this chat.");
  expect(note(state({ on: [{ conversation_id: "b", since: 0 }] }))).toBe("");
});

test("there is no shield where no agent could use them", () => {
  expect(useful(state(), project())).toBe(true);
  expect(useful(state({ here: "always" }), project()), "the user should know").toBe(true);
  expect(useful(state(), undefined)).toBe(false);
  expect(useful(state({ here: "none" }), project())).toBe(false);
  expect(useful(state(), project({ permission_mode: "READ_ONLY" }))).toBe(false);
  expect(useful(state({}, { off: ["run_as_admin"] }), project())).toBe(false);
});
