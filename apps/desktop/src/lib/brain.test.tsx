// What the window says about the things the app keeps for later chats, and how they come in and go out.

import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { FindingCard } from "../pages/brain";
import { Found } from "../pages/brain/move";
import { NoteLine, Waiting } from "../pages/brain/notes";
import { Learned } from "../pages/chat/learned";
import { broughtText, kindOf, learnedText, sumOf } from "./brain";
import type { BrainFile, Finder, LocalEngine, Note, NotesOf, Project, State } from "./types";

const note = (more: Partial<Note> = {}): Note => ({
  ...{ id: "n", project_id: null, kind: "decision", text: "Prices are shown with tax.", source: "learned", pinned: false, private: false, state: "on", why: null },
  ...{ instead_of: null, conversation_id: null, run_id: null, created_at: 0, updated_at: 0 },
  ...more,
});
const waits = (more: Partial<Note> = {}) => note({ state: "waiting", why: "A web page was read in this chat.", ...more });

test("the line below an answer counts what was learned, and what waits", () => {
  const all: [Note[], string][] = [
    [[note()], "Learned 1 thing"],
    [[note(), note()], "Learned 2 things"],
    [[waits()], "Learned 1 thing, and it waits for your OK"],
    [[note(), waits()], "Learned 2 things, 1 waits for your OK"],
    [[note(), waits(), waits()], "Learned 3 things, 2 wait for your OK"],
  ];
  for (const [notes, text] of all) expect(learnedText(notes)).toBe(text);
  expect(renderToStaticMarkup(<Learned notes={[]} />)).toBe("");
  expect(renderToStaticMarkup(<Learned notes={[note()]} />)).toContain("Learned 1 thing");
});

test("bringing notes in is told in one sentence", () => {
  const all: [number[], string][] = [
    [[1, 0, 0, 0], "1 note came in."],
    [[12, 1, 3, 0], "12 notes came in, 1 note is newer now, 3 notes were here already."],
    [[0, 2, 1, 4], "2 notes are newer now, 1 note was here already, 4 notes stayed out."],
    [[0, 0, 0, 0], "There was nothing in it."],
  ];
  for (const [[added, renewed, same, left_out], text] of all) expect(broughtText({ added, renewed, same, left_out })).toBe(text);
});

test("a kind that this version does not know keeps its own name", () => {
  expect([kindOf(note())[0], kindOf(note({ kind: "constraint" }))[0], kindOf(note({ kind: "recipe" }))[0]]).toEqual(["Decision", "Must not", "recipe"]);
  const counts = [{ project_id: null, notes: 3, waiting: 1, off: 0, private: 1, learned: 2 }, { project_id: "p", notes: 4, waiting: 0, off: 1, private: 0, learned: 0 }] as NotesOf[];
  expect([sumOf(counts, "notes"), sumOf(counts, "private"), sumOf([], "notes")]).toEqual([7, 1, 0]);
});

test("a note that waits says why, and can be kept, changed or deleted", () => {
  const show = (...notes: Note[]) => renderToStaticMarkup(<Waiting notes={notes} place={() => "Everywhere"} />);
  expect(show()).toBe("");
  const one = show(waits());
  for (const part of ["1 note waits for your OK", "can hide instructions", "A web page was read in this chat.", ">Keep<", "Change and keep", "Everywhere"]) expect(one).toContain(part);
  expect(one, "there is only one").not.toContain("Keep all");
  expect(one).not.toContain("takes the place of");
  const two = show(waits(), waits({ id: "m", instead_of: "old" }));
  for (const part of ["2 notes wait for your OK", "Keep all", "Delete all", "takes the place of an older note"]) expect(two).toContain(part);
});

test("a note shows who wrote it, and what is set for it", () => {
  const show = (more: Partial<Note & { talk: string | null }> = {}) => renderToStaticMarkup(<NoteLine n={note(more)} onEdit={() => {}} />);
  expect(show({ conversation_id: "c", talk: "The shop" })).toMatch(/learned in <a href="[^"]*\/chat\/c"[^>]*>The shop/);
  expect(show({ conversation_id: "gone", talk: null }), "its chat was deleted").not.toContain("<a");
  expect(show({ source: "you" })).toContain("yours");
  expect(show()).toContain("Make it private");
  expect(show({ private: true })).toContain("only models on your own PCs get it. Click to let others have it.");
  expect(show({ pinned: true })).toContain("Click to send it only when it fits");
  const off = show({ state: "off" });
  expect(off).toContain("Switch it on again");
  expect(off, "it would not go along").toMatch(/aria-label="Send along with every question"[^>]*disabled|disabled=""[^>]*aria-label="Send along with every question"/);
  expect(show({ state: "waiting" }), "first a yes, then the rest").not.toContain("Make it private");
});

const MB = 1024 ** 2;
const missing: LocalEngine = {
  ...{ state: "missing", there: null, old: null, first: "cpu", version: "b1", released: "2026-12-24", licence: "MIT", page: "https://example.com", work: null, problem: null },
  choices: [{ id: "cpu", name: "For every PC", size: 20 * MB, card: false, fits: true }],
};
const model: Finder["models"][number] = {
  ...{ id: "qwen", does: "find", name: "Qwen3 Embedding", about: "", licence: "apache-2.0", size: 639 * MB, page: "https://example.com/model", languages: [], speakers: [] },
  ...{ speed: false, card: false, fits: true, here: false, ready: false, file: null, coming: null },
};
const finder = (more: Partial<Finder> = {}, here: Partial<typeof model> = {}): Finder => ({
  ...{ models: [{ ...model, ...here }], finds: "qwen", engine: { state: "ready" }, places: {}, works: false, notes: { all: 40, ready: 0 } },
  ...more,
});
const card = (v: Finder, meaning = true) => renderToStaticMarkup(<FindingCard v={v} state={{ settings: { brain: { meaning } } } as State} />);

test("one click brings the small model that finds by meaning, and it says how far it is", () => {
  const first = card(finder());
  for (const part of ["Get it, 639 MB", "apache-2.0", "https://example.com/model", "only when nothing else is going on"]) expect(first).toContain(part);
  expect(card(finder({ engine: missing }, { here: true })), "the model is here, and what runs it is not").toContain("Install llama.cpp");
  expect(card(finder({ engine: { ...missing, work: { name: "x", size: 20 * MB, done: 0, waits: null } } }, { here: true }))).toContain("is on its way");
  const comes = card(finder({}, { coming: { id: "d", repo: "x", name: "x", size: 639 * MB, state: "loading", problem: null, done: 64 * MB, speed: null, waits: null } }));
  expect(comes).toContain("64 MB of 639 MB");
  expect(comes).not.toContain("Get it");
  const reads = card(finder({ works: true, notes: { all: 40, ready: 12 } }, { here: true, ready: true }));
  expect(reads).toContain(">On<");
  expect(reads).toContain("12 of 40 notes are ready");
  expect(card(finder({ works: true, notes: { all: 40, ready: 40 } }, { here: true, ready: true }))).toContain("All 40 notes are ready.");
  const off = card(finder({}, { here: true }), false);
  expect(off).toContain("Switch it on");
  expect(off, "nobody is asked to download what is switched off").not.toContain("Get it");
  // Another PC does it, so it counts what is missing there.
  const far = card(finder({ places: { find: { id: "pc_1", name: "BEDROOM", engine: missing } } }, { here: true }));
  expect(far).toContain("With a small model on BEDROOM");
  expect(far).toContain("Install llama.cpp");
});

test("a file with notes says what is in it, and where the notes of unknown projects go is asked", () => {
  const view: BrainFile = {
    ...{ made_at: "2026-12-24T10:00:00Z", notes: 9, private: 2, waiting: 0, sum: { added: 0, renewed: 0, same: 0, left_out: 0 } },
    projects: [{ id: "a", name: "Tea shop", notes: 4, here: { id: "p1", name: "Tea shop" } }, { id: "b", name: "Garden", notes: 1, here: null }],
  };
  const projects = [{ id: "p1", name: "Tea shop" }, { id: "p2", name: "Old one", archived: true }] as Project[];
  const show = (mine: boolean | null, places = {}) => renderToStaticMarkup(<Found view={view} projects={projects} mine={mine} onMine={() => {}} places={places} onPlaces={() => {}} />);
  const asks = show(null);
  for (const part of ["9 notes", "Dec", "2 of them private", "The notes of Tea shop go to the project of the same name here.", "One project in the file is not known here", "Garden"]) expect(asks).toContain(part);
  expect(asks, "nobody may click it away without reading").not.toContain('checked=""');
  expect(asks, "they stay out until the user says where").toMatch(/<option value="leave out" selected/);
  expect(asks).not.toContain("Old one");
  expect(show(false)).toContain('checked=""');
  expect(show(true, { b: "p1" })).toMatch(/<option value="p1" selected/);
});
