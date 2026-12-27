import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { type TurnData, turnsOf } from "../pages/chat/turn";
import { Form } from "../pages/media/form";
import { FlowRow, asBefore, propose, wishOf } from "../pages/media/comfy";
import { About, AtWork, Made, PieceCard } from "../pages/media/piece";
import { MakerRow, Makers } from "../pages/media/setup";
import { again, comes, factsOf, given, noteOf, shapeOf, shownIn, standing, toGet, write } from "./media";
import type { Dial, Flow, FlowFound, LocalDownload, Maker, MediaView, OpenConversation, Piece, State, Stored } from "./types";

const GB = 1024 ** 3;
const dial = (id: string, more: Partial<Dial> = {}): Dial => ({ id, name: id, note: "", kind: "whole", usual: null, least: null, most: null, step: null, choices: [], first: false, ...more });
const fox: Maker = {
  ...{ id: "fox", makes: "picture", name: "Fox 1", about: "Paints foxes.", licence: "MIT", page: "https://example.com", size: 9 * GB, missing: 0, here: true, coming: [] },
  ...{ suits: true, card: 8 * GB, suggested: true, begins: false, languages: [], used: true },
  shapes: [["Square", 1024, 1024], ["Wide", 1344, 768]],
  dials: [dial("width", { name: "Width", usual: 1024, least: 256, most: 2048, first: true }), dial("height", { name: "Height", usual: 1024, least: 256, most: 2048, first: true }), dial("steps", { name: "Steps", note: "Made for 8.", usual: 8, least: 1, most: 50 })],
};
const download = (id: string, size: number): LocalDownload => ({ id, repo: "a/b", name: id, size, state: "loading", problem: null });
const engine = {
  ...{ title: "paint.cpp", lacks: null, state: "ready" as const, there: { build: "cuda", name: "For NVIDIA cards", card: true, devices: ["a card"] }, old: null, first: "cuda" },
  ...{ version: "v1", released: "2026-12-24", licence: "MIT", page: "https://example.com", work: null, problem: null },
  choices: [{ id: "cuda", name: "For NVIDIA cards", size: 1 * GB, card: true, fits: true }],
};
const view = (more: Partial<MediaView> = {}): MediaView => ({ models: [fox], engines: { pictures: engine, sounds: engine, films: engine }, now: null, waiting: [], ready: { picture: true, video: false, music: false, sound: false, speech: false, words: false }, ...more });
const piece: Piece = {
  ...{ id: "m1", makes: "picture", model: "fox", model_name: "Fox 1", words: "A red fox", values: { width: 512, height: 768 }, seed: 7, first_id: null, status: "DONE", problem: null },
  ...{ artifact_id: "file_1", seconds: null, conversation_id: null, run_id: null, created_at: 1_000_000, started_at: 1_000_000, finished_at: 1_085_000, name: "a-red-fox.png", mime: "image/png", size: 9 },
};
const state = { settings: { media: { pictures: "auto", sounds: "auto", models: {} }, voice: { speaker: "", speed: 1 } }, system: "windows" } as unknown as State;
const text = (html: string) => html.replace(/<[^>]+>/g, " ").replaceAll("&#x27;", "'").replaceAll("&quot;", '"').replace(/\s+/g, " ");

test("a field shows the usual value until somebody types, and an empty one leaves it to the model", () => {
  const dials = [dial("seconds", { kind: "number", usual: 3 }), dial("bpm"), dial("lyrics", { kind: "lines", usual: "" })];
  expect(dials.map((d) => shownIn(d, {}))).toEqual(["3", "", ""]);
  expect(given(dials, {})).toEqual({});
  expect(given(dials, { seconds: " 2,5 ", bpm: "", lyrics: "Rain, rain" })).toEqual({ seconds: "2.5", lyrics: "Rain, rain" });
  expect(noteOf(fox.dials[2])).toBe("Made for 8. From 1 to 50.");
});

test("a shape is chosen as long as both of its numbers stand there", () => {
  expect(shapeOf(fox, {})).toBe("Square");
  expect(shapeOf(fox, { width: "1344", height: "768" })).toBe("Wide");
  expect(shapeOf(fox, { width: "1000" })).toBe("");
});

test("the form offers the first values at once and the others under More", () => {
  const html = renderToStaticMarkup(<Form makes="picture" v={view()} state={state} />);
  const [first, more] = [html.slice(0, html.indexOf("<details")), html.slice(html.indexOf("<details"))];
  expect(text(first)).toContain("Width");
  expect(text(first)).not.toContain("Steps");
  expect(text(more)).toContain("Steps");
  expect(text(more)).toContain("Seed");
  expect(more, "one model is no choice").not.toContain(">Model<");
  expect(html, "without words there is nothing to make").toMatch(/<button[^>]*disabled[^>]*>[^<]*<svg[\s\S]*?Make the picture/);
  const two = renderToStaticMarkup(<Form makes="picture" v={view({ models: [fox, { ...fox, id: "owl", name: "Owl 2", used: false }] })} state={state} />);
  expect(two).toContain(">Model<");
});

test("a piece goes back into the form without its seed", () => {
  again({ ...piece, values: { width: 512, height: 768, lyrics: "", bpm: null } });
  const html = renderToStaticMarkup(<Form makes="picture" v={view()} state={state} />);
  expect(html).toContain("A red fox</textarea>");
  expect(html).toContain('value="768"');
  expect(html).not.toContain('value="7"');
  write("picture", { words: "", values: {} });
});

test("what a model still needs is told with its program, and what comes for another one is not its own", () => {
  const missing = { ...fox, here: false, missing: 5 * GB };
  expect(toGet(missing, view())).toBe(5 * GB);
  const without = view({ engines: { pictures: { ...engine, state: "missing", there: null }, sounds: engine, films: engine } });
  expect(toGet(missing, without)).toBe(6 * GB);
  expect(comes({ ...missing, coming: [download("the part that reads", 2 * GB)] })).toBe(false);
  expect(comes({ ...missing, coming: [download("all of it", 5 * GB)] })).toBe(true);
  const row = (m: Partial<Maker>) => text(renderToStaticMarkup(<MakerRow m={{ ...missing, ...m }} v={without} />));
  expect(row({})).toContain("Get it (6 GB)");
  expect(row({})).toContain("Right for this computer");
  const small = row({ suits: false });
  expect(small).toContain("works best with 8 GB of graphics memory");
  expect(small, "that would say the opposite").not.toContain("Right for this computer");
  expect(row({ coming: [download("all of it", 5 * GB)] })).toContain("Pause");
});

test("the program stands below its models, with what goes without it", () => {
  const show = (v: MediaView) => text(renderToStaticMarkup(<Makers makes="picture" v={v} state={state} />));
  expect(show(view())).toContain("paint.cpp v1 Ready");
  const none = view({ models: [{ ...fox, here: false, missing: GB }], engines: { pictures: { ...engine, state: "missing", there: null }, sounds: engine, films: engine } });
  expect(show(none), "one click on the model brings it along").not.toContain("paint.cpp");
  const old = view({ engines: { pictures: { ...engine, lacks: "Pictures need macOS 26." }, sounds: engine, films: engine } });
  const html = show(old);
  expect(html.trim()).toMatch(/^Pictures need macOS 26\. +Your ComfyUI/);
  expect(html, "nothing to load that could not be used").not.toMatch(/Get it|Fox 1/);
});

test("how far something is stands in plain words", () => {
  const open = { ...piece, status: "WORKING" as const };
  const now = (what: "waiting" | "loading" | "making" | "finishing", share = 0) => ({ id: "m1", what, share, preview: null });
  expect(standing({ ...piece, status: "WAITING" }, now("making", 0.4))).toBe("Waits for its turn");
  expect(standing(open, now("waiting"))).toBe("Waits until no model is answering");
  expect(standing(open, now("loading"))).toBe("Loading the model");
  expect(standing(open, now("making", 0.375))).toBe("38% done");
  expect(standing(open, now("making")), "a program that does not count its steps").toBe("At work");
  expect(standing(open, now("finishing"))).toBe("Almost done");
  expect(renderToStaticMarkup(<AtWork p={open} now={now("making")} />)).not.toContain("progressbar");
});

test("the gallery says what a piece is, and why there is none", () => {
  expect(factsOf(piece)).toBe("512 × 768 · Fox 1");
  expect(factsOf({ ...piece, makes: "music", values: {}, seconds: 61.4, model_name: "Song 1" })).toBe("1:01 · Song 1");
  const failed = text(renderToStaticMarkup(<PieceCard p={{ ...piece, status: "FAILED", artifact_id: null, problem: "There was not enough memory for this." }} />));
  expect(failed).toContain("There was not enough memory for this.");
  const about = text(renderToStaticMarkup(<About p={piece} maker={fox} onClose={() => {}} />));
  for (const part of ["Width 512", "Seed 7", "it took 1 min 25 s"]) expect(about).toContain(part);
});

test("a chat shows what was made at the answer it belongs to", () => {
  const said = (id: string, role: string, run_id: string) => ({ id, role, run_id, parts: [{ type: "text", text: id }], created_at: 1 }) as unknown as Stored;
  const run = (id: string) => ({ id, status: "COMPLETED" }) as OpenConversation["runs"][number];
  const open = {
    ...{ conversation: { id: "c" }, runs: [run("r1"), run("r2")], steps: [], pictures: [], learned: [], errand: null, web_chats: [], film: null, more: false },
    messages: [said("q1", "user", "r1"), said("a1", "assistant", "r1"), said("q2", "user", "r2"), said("a2", "assistant", "r2")],
    made: [{ ...piece, run_id: "r2" }],
  } as unknown as OpenConversation;
  expect(turnsOf(open).map((t: TurnData) => t.made.length)).toEqual([0, 1]);
  expect(renderToStaticMarkup(<Made pieces={[{ ...piece, status: "STOPPED", artifact_id: null }]} />), "nothing came of it").toBe("");
  expect(text(renderToStaticMarkup(<Made pieces={[piece]} />))).toContain("512 × 768");
});

const cfg = dial("cfg", { name: "Cfg", kind: "number", usual: 8, least: 0, most: 100, goes: "3/cfg" });
const found: FlowFound = {
  graph: {},
  lacks: [],
  reading: {
    ...{ makes: "picture", ending: "png", seeds: ["3/seed"], firsts: [["10/image", "Load Image"]] },
    words: [
      ["6/text", "Positive"],
      ["7/text", "Negative"],
    ],
    values: [
      { dial: dial("width", { name: "Width", goes: "5/width", first: true }), likely: true },
      { dial: dial("text", { name: "What it should not show", kind: "lines", goes: "7/text" }), likely: true },
      { dial: cfg, likely: false },
    ],
  },
};

test("a workflow is proposed with what most people set, and only that goes along", () => {
  const draft = propose(found, "picture", null);
  expect([draft.words, draft.first, Object.keys(draft.values)]).toEqual(["6/text", "10/image", ["5/width", "7/text"]]);
  const wish = wishOf(found, { ...draft, name: "Mine", values: { ...draft.values, "5/width": { name: "  Broad ", first: false } } });
  expect(wish.dials.map((d) => [d.id, d.name, d.first])).toEqual([
    ["width", "Broad", false],
    ["text", "What it should not show", false],
  ]);
  expect(wishOf(found, { ...draft, words: "7/text" }).dials.map((d) => d.id), "the words do not stand there twice").toEqual(["width"]);
  const song: FlowFound = { ...found, reading: { ...found.reading, makes: "music" } };
  expect([propose(song, "sound", null).makes, propose(song, "picture", null).makes]).toEqual(["sound", "music"]);
});

test("changing a workflow keeps what was chosen, also while ComfyUI is closed", () => {
  const old: Flow = { id: "flow_1", name: "Mine", makes: "picture", graph: {}, words: "6/text", seeds: [], first: null, ending: "webp", dials: [{ ...cfg, name: "Strength", most: 12 }] };
  const draft = propose(found, "picture", old);
  expect([draft.id, draft.first, draft.values]).toEqual(["flow_1", "", { "3/cfg": { name: "Strength", first: false } }]);
  const closed = asBefore(found, old, false);
  expect([closed.reading.ending, wishOf(closed, draft).dials[0].most]).toEqual(["webp", 12]);
  expect(asBefore(found, old, true).reading.values[2].dial.most).toBe(100);
});

test("a workflow stands apart from the models that can be downloaded", () => {
  const mine: Maker = { ...fox, id: "flow_1", name: "Bottles", flow: true, size: 0, used: false };
  const row = text(renderToStaticMarkup(<FlowRow m={mine} onChange={() => {}} />));
  expect(row).toContain("Bottles");
  expect(row).toContain("Use it");
  const all = text(renderToStaticMarkup(<Makers makes="picture" v={view({ models: [fox, mine] })} state={state} />));
  expect(all.match(/Bottles/g)).toHaveLength(1);
  expect(all).toContain("Your ComfyUI");
});
