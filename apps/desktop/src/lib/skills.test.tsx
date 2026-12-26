// What the window says about skills, and what it sends.

import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { Callable } from "../pages/chat/composer";
import { Files } from "../pages/chat/turn";
import { FoundLine, Seen, SkillFields, SkillLine, stands } from "../pages/skills";
import { CALLED, asName, atFirst, call, changesOf, fitting, formOf, typing, unsaved } from "./skills";
import type { FoundSkill, Part, Skill, WholeSkill } from "./types";

const skill = (more: Partial<FoundSkill> = {}): FoundSkill => ({
  ...{ name: "tea", about: "Brews tea", by_hand: false, license: "", needs: "", tools: "", files: [], size: 90, on: true, place: null, changed: false, problem: null, hash: "" },
  ...{ text: "Boil the water first.", warnings: [], replaces: false, same: false, hides: false },
  ...more,
});

test("whatever somebody types becomes a name that every program knows", () => {
  for (const [typed, name] of [
    ["Release Notes", "release-notes"],
    ["PDF  Forms (new)", "pdf-forms-new-"],
    ["--tea", "tea"],
    ["Müller & Söhne", "muller-sohne"],
    ["release-", "release-"],
    ["茶", ""],
    ["x".repeat(80), "x".repeat(64)],
  ])
    expect(asName(typed)).toBe(name);
  expect(changesOf({ ...formOf(), name: "release-" }).name, "the hyphen at the end was only on the way to more").toBe("release");
});

test("a / at the beginning of a message calls a skill, and nowhere else", () => {
  for (const [before, typed] of [["/", ""], ["/te", "te"], ["  /Tea", "tea"], ["/tea-time", "tea-time"]]) expect(typing(before)).toBe(typed);
  for (const before of ["", "tea", "a /te", "/tea ", "/home/me", "/tea\n", "/täg"]) expect(typing(before), before).toBe(null);
  const all = [
    { name: "cake", about: "Bakes. Goes well with tea" },
    { name: "green-tea", about: "Not too hot" },
    { name: "release-notes", about: "Says what is new" },
    { name: "tea", about: "Brews" },
    { name: "tea-time", about: "At five" },
  ];
  const names = (typed: string) => fitting(all, typed).map((s) => s.name);
  expect(names("")).toEqual(["cake", "green-tea", "release-notes", "tea", "tea-time"]);
  expect(names("tea")).toEqual(["tea", "tea-time", "green-tea", "cake"]);
  expect(names("te"), "not the one with no-te-s").toEqual(["tea", "tea-time", "green-tea"]);
  expect(names("no")).toEqual(["release-notes"]);
  expect(names("ease")).toEqual(["release-notes"]);
  expect(names("soup")).toEqual([]);
  expect(call("/te", 3, "tea")).toEqual({ text: "/tea ", spot: 5 });
  expect(call("/te for two", 3, "tea")).toEqual({ text: "/tea for two", spot: 5 });
  expect(call("/make it short", 1, "tea"), "typed before what stood there").toEqual({ text: "/tea make it short", spot: 5 });
});

test("the list behind the / says what fits, and what still waits for a yes", () => {
  const show = (waiting: number) =>
    renderToStaticMarkup(<Callable id="l" all={[skill(), skill({ name: "cake", place: ".claude/skills/cake" })]} at={1} waiting={waiting} project="p1" onAt={() => {}} onPick={() => {}} />);
  const none = show(0);
  expect(none).toMatch(/id="l-cake"[^>]*aria-selected="true"/);
  expect(none).toMatch(/id="l-tea"[^>]*aria-selected="false"/);
  expect(none.match(/project<\/span>/g)).toHaveLength(1);
  expect(none).not.toContain("for your yes");
  expect(show(1)).toMatch(/One skill in this project waits for your yes.*href="\/projects\/p1">Look at it</);
  expect(show(3)).toContain("3 skills in this project wait");
});

test("only what the user has changed is sent", () => {
  const was = skill();
  expect(changesOf(formOf(was), was)).toEqual({});
  expect(changesOf({ ...formOf(was), text: "Not too hot.", name: "green-tea" }, was)).toEqual({ text: "Not too hot.", name: "green-tea" });
  expect(changesOf({ name: "a", about: "b", text: "c", by_hand: true })).toEqual({ name: "a", about: "b", text: "c", by_hand: true });
});

test("what was typed and not saved stands there again", () => {
  const show = (was?: WholeSkill) => renderToStaticMarkup(<SkillFields was={was} onClose={() => {}} />);
  const save = (html: string) => html.match(/<button[^>]*>Save<\/button>/)![0];
  expect(save(show())).toContain('disabled=""');
  unsaved.set("", { name: "soup", about: "Cooks", text: "Stir it.", by_hand: true });
  const again = show();
  for (const part of ["Stir it.", "/soup", "what you had typed before", 'checked=""']) expect(again).toContain(part);
  expect(save(again)).not.toContain('disabled=""');
  const other = show(skill({ files: [{ path: "a.md", size: 2048 }] }));
  for (const part of ["Change tea", "Boil the water first.", "1 other file", "2 KB"]) expect(other).toContain(part);
  expect(other).not.toContain("Stir it.");
  expect(save(other), "nothing has changed yet").toContain('disabled=""');
  unsaved.clear();
  expect(show()).not.toContain("what you had typed before");
  expect(show(skill({ problem: "It does not say what it is for." }))).toContain("It does not say what it is for.");
});

test("a line says what a skill is for, or why it cannot be used", () => {
  const show = (more: Partial<Skill> = {}) => renderToStaticMarkup(<SkillLine skill={skill(more)} onEdit={() => {}} />);
  const good = show({ needs: "Requires Python 3", files: [{ path: "a.py", size: 1 }, { path: "b.py", size: 1 }] });
  for (const part of ["Brews tea", "2 other files · Requires Python 3", 'checked=""']) expect(good).toContain(part);
  expect(good).not.toContain("only when you call it");
  expect(show({ by_hand: true, on: false })).toMatch(/only when you call it/);
  const bad = show({ problem: "Its SKILL.md is not a text.", on: false });
  for (const part of ["cannot be used", "is not a text", 'disabled=""']) expect(bad).toContain(part);
  expect(bad).not.toContain("Brews tea");
});

test("whoever brings a skill in sees what it says and what to look out for", () => {
  const show = (more: Partial<FoundSkill>, on = true) => renderToStaticMarkup(<FoundLine skill={skill(more)} on={on} onPick={() => {}} />);
  const new_ = show({ warnings: ["It brings programs that a model can run: scripts/a.py."], files: [{ path: "scripts/a.py", size: 5 }] });
  for (const part of ["Boil the water first.", "programs that a model can run", "scripts/a.py", 'checked=""']) expect(new_).toContain(part);
  expect(new_).not.toMatch(/yours|already/);
  expect(show({ replaces: true })).toContain("takes the place of yours");
  expect(show({ replaces: true, same: true })).toContain("you have it already");
  const bad = show({ problem: "It has more than 500 files." }, false);
  expect(bad).toMatch(/type="checkbox"[^>]*disabled=""/);
  expect(bad).toContain("cannot come in");
  const all = [skill(), skill({ name: "mine", replaces: true }), skill({ name: "odd", hides: true }), skill({ name: "broken", problem: "x" })];
  expect(atFirst(all)).toEqual(["tea"]);
});

test("one of a project says how it stands, and where each of its files can be read", () => {
  const at = { place: ".claude/skills/tea", on: false };
  const all: [Partial<Skill>, string][] = [
    [{ on: true }, "in use"],
    [{ changed: true }, "changed since your yes"],
    [{}, "waits for your yes"],
    [{ problem: "x", changed: true }, "cannot be used"],
  ];
  for (const [more, word] of all) expect(stands(skill({ ...at, ...more }))[0]).toBe(word);
  const show = (more: Partial<WholeSkill>) => renderToStaticMarkup(<Seen skill={skill({ ...at, ...more })} project="p1" />);
  const waits = show({ files: [{ path: "scripts/a b.py", size: 5 }], warnings: ["There is more in its folder."] });
  for (const part of ["Say yes only if you trust", "Boil the water first.", "There is more in its folder.", "<details open"]) expect(waits).toContain(part);
  expect(waits).toMatch(/href="\/projects\/p1\/files\?path=\.claude%2Fskills%2Ftea%2Fscripts%2Fa(\+|%20)b\.py"/);
  expect(show({ on: true })).not.toContain("Say yes only");
});

test("a message shows the skill that it has called, and not as a file to save", () => {
  const parts = [{ type: "text", text: "/tea for two" }, { type: "file", name: "tea", mime: CALLED, data: "artifact:a1" }] as unknown as Part[];
  const html = renderToStaticMarkup(<Files parts={parts} />);
  expect(html).toContain("The skill that was used for this");
  expect(html).toContain(">tea<");
  expect(html).not.toContain("<button");
});
