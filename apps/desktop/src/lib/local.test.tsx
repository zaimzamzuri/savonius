import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { EngineCard, Wrong, beside } from "../pages/local/engine";
import { Find, Recommended } from "../pages/local/find";
import { ModelCard, SmallCard } from "../pages/local/model";
import { ForStrata } from "../pages/local/strata";
import { FoundDialog, OptimizeDialog } from "../pages/local/optimize";
import { TuningDialog } from "../pages/local/tuning";
import { builtIn, engineOf, fitOf, gain, known, lies, onItsWay, oneMemory, repoOf, smallest } from "./local";
import { OnPc, there as pc } from "./pcs";
import type { LocalEngine, LocalModel, LocalPick, LocalView, OtherEngine, Outcome, StrataModel, Trial, Tuning } from "./types";

test("a card and a processor go by the name people know", () => {
  const names = {
    "NVIDIA GeForce RTX 3080 Ti": "RTX 3080 Ti",
    "NVIDIA RTX A2000 12GB": "RTX A2000 12GB",
    "AMD Radeon RX 7800 XT": "Radeon RX 7800 XT",
    "Intel(R) Arc(TM) A770 Graphics": "Arc A770 Graphics",
    "AMD Ryzen 7 5700X3D 8-Core Processor": "Ryzen 7 5700X3D",
    "AMD Ryzen 7 8845HS w/ Radeon 780M Graphics": "Ryzen 7 8845HS w/ Radeon 780M Graphics",
    "13th Gen Intel(R) Core(TM) i7-13700K": "Core i7-13700K",
    "Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz": "Core i7-8700K",
    AMD: "AMD",
    "": "",
  };
  for (const [name, short] of Object.entries(names)) expect(known(name)).toBe(short);
});

const GB = 1024 ** 3;
const tuning: Tuning = {
  ...{ context: null, card_layers: null, card_spare: null, experts: "auto", processor_share: null, threads: null, reading_threads: null },
  ...{ batch: null, micro_batch: null, ahead: [], ahead_most: null, helper: null, eyes: null, eyes_in_ram: false, exact: null },
  ...{ at_once: null, remember: null, load: null, idle_minutes: null, extra: "" },
};
const facts = { name: "Tea 9B", architecture: "tea", licence: "apache-2.0", context: 262_144, layers: 32, weights: 5 * GB, experts: 0, tools: true, thinks: false, predicts: false, part: "model" as const };
const need = { all: 7 * GB, core: 7 * GB, experts: false };
const model: LocalModel = {
  ...{ id: "tea", route_id: "this-pc:tea", title: "Tea 9B Q4", name: "Tea 9B", label: "Q4", place: "maker/tea/tea-q4.gguf", size: 5 * GB, runs: "llama", facts, eyes: [], helpers: [] },
  ...{ state: "off", coming: false, problem: null, need, fit: "card", tuning, context: 32_768, abilities: null, ran: null, outcome: null },
  ...{ tuned_at: null, used_at: null, tuned_here: null },
};
const engine: LocalEngine = {
  ...{ state: "ready", there: { build: "cuda", name: "For NVIDIA cards", card: true, devices: ["CUDA0: a card"] }, old: null, first: "cuda" },
  ...{ version: "b1", released: "2026-12-24", licence: "MIT", page: "https://example.com", work: null, problem: null },
  choices: [{ id: "cuda", name: "For NVIDIA cards", size: 600 * 1024 ** 2, card: true, fits: true }],
};
const view = {
  ...{ folder: { path: "E:\\models", usual: false, room: 79 * GB, better: null }, engine, models: [], picks: [], downloads: [], optimizing: null },
  ...{ machine: { processor: { name: "", cores: 8, fast_cores: 8, threads: 16 }, memory: { total: 48 * GB, free: 20 * GB }, cards: [] }, drives: [] },
} as LocalView;
/** On the page about another PC of the user. */
const at = (what: ReactNode) => renderToStaticMarkup(<OnPc value={pc({ id: "pc_1", name: "BEDROOM" })}>{what}</OnPc>);
const card = (more: Partial<LocalModel>, v: Partial<LocalView> = {}) => renderToStaticMarkup(<ModelCard m={{ ...model, ...more }} v={{ ...view, ...v }} idle={10} minutes={10} />);

test("a model is found by its name, by its address, and by the name that llama.cpp takes", () => {
  const name = "maker/Tea-9B-GGUF";
  for (const typed of [name, ` ${name} `, `${name}:Q4_K_M`, `https://huggingface.co/${name}`, `huggingface.co/${name}/tree/main`, `hf.co/${name}?show=tea.gguf`]) expect(repoOf(typed), typed).toBe(name);
  for (const words of ["", "tea", "tea 9b / small", "a/b/c", "coding and/or writing", "https://huggingface.co/models?search=a/b"]) expect(repoOf(words), words).toBeNull();
});

test("a download says how much is there and how long the rest takes", () => {
  const d = { state: "loading" as const, size: 6 * GB, done: 2 * GB, speed: 20 * 1024 ** 2 };
  expect(onItsWay(d)).toBe("2 GB of 6 GB · 20 MB a second · about 4 min left");
  expect(onItsWay({ ...d, speed: 1024 ** 2 })).toContain("about 1 h 9 min left");
  expect(onItsWay({ ...d, speed: null }), "nothing is guessed").toBe("2 GB of 6 GB");
  expect(onItsWay({ state: "waiting", size: GB })).toBe("1 GB, waits for its turn");
  expect(onItsWay({ ...d, waits: "The line is dead." }), "and why nothing comes").toBe("2 GB of 6 GB · The line is dead. The app keeps trying.");
});

test("where a model lies counts the part that sees pictures", () => {
  const taken = { card: 8 * GB, ram: 3 * GB, eyes: GB, layers: null };
  expect(lies(taken, false, false)).toBe("9 GB on the card, 3 GB in RAM");
  expect(lies(taken, true, false)).toBe("8 GB on the card, 4 GB in RAM");
  expect(lies({ ...taken, card: 0 }, false, false), "without a card it is in RAM too").toBe("4 GB in RAM");
  const file = (size: number) => ({ label: "", file: { path: String(size), size } });
  expect([smallest([file(3), file(1), file(2)])?.file.size, smallest([])]).toEqual([1, undefined]);
});

const trial = (t: Tuning, step: number): Trial => ({ tuning: t, step, apart: 0.02, speed: { reading: 900.4, writing: 42.4, rewriting: 60 }, taken: { card: 0, ram: 0, eyes: 0, layers: null } });

test("measured numbers are shown only with the settings they belong to", () => {
  const found = { ...tuning, micro_batch: 1024 };
  const outcome: Outcome = { goal: "balanced", before: trial(tuning, 10), after: trial(found, 8), tried: [], cut: false };
  expect(gain(outcome)).toBe(0.25);
  const tuned = { outcome, tuned_at: Date.now(), tuned_here: true };
  const now = card({ ...tuned, tuning: found });
  expect(now).toContain("Reads 900 and writes 42 tokens a second");
  expect(now).toContain("25% faster since Optimize");
  expect(card({ ...tuned, tuning: { ...found, threads: 2 } })).not.toContain("tokens a second");
  expect(card({ ...tuned, tuning: found, tuned_here: false })).toContain("have changed since Optimize ran");
});

test("a model says how it stands", () => {
  expect(card({})).toContain("not in memory · 5 GB · remembers 32,768 tokens · needs about 7 GB of memory");
  const ran = { taken: { card: 6 * GB, ram: 0, eyes: 0, layers: [32, 32] as [number, number] }, loading: 4, engine: "b1" };
  const there = card({ state: "ready", ran });
  expect(there).toContain("in memory · 5 GB · remembers 32,768 tokens · 6 GB on the card");
  expect(there).toContain("Take it out");
  // Without llama.cpp, or while Optimize is at work, nothing can be loaded.
  const buttons = (html: string) => html.match(/<button[^>]*disabled=""/g)?.length ?? 0;
  expect(buttons(card({}))).toBe(0);
  expect(buttons(card({}, { engine: { ...engine, state: "missing", there: null } }))).toBe(2);
  expect(card({ problem: "The file is broken." })).toContain("The file is broken.");
});

test("the graphics part of a Mac works in the RAM, so there is one memory to speak of", () => {
  const cards = [{ name: "Apple M1", memory: 5 * GB, free: 4 * GB, shared: true, driver: "", busy: null }];
  const mac = { machine: { ...view.machine, cards } };
  expect([oneMemory(mac.machine), oneMemory(view.machine)]).toEqual([true, false]);
  const ran = { taken: { card: 3 * GB, ram: GB, eyes: GB, layers: [32, 32] as [number, number] }, loading: 4, engine: "b1" };
  const text = card({ state: "ready", ran }, mac);
  expect(text).toContain("remembers 32,768 tokens · 5 GB of memory");
  expect(text).not.toMatch(/the card|graphics card|in RAM/);
  for (const fit of ["card", "slow", "too_large"] as const) {
    expect(fitOf(fit, mac.machine)[2], fit).not.toMatch(/card|RAM/);
    expect(fitOf(fit, view.machine)).not.toBe(undefined);
  }
  expect(fitOf("card", view.machine)[2]).toContain("graphics card");
  const outcome: Outcome = { goal: "balanced", before: { ...trial(tuning, 10), taken: ran.taken }, after: { ...trial(tuning, 8), taken: ran.taken }, tried: [], cut: false };
  const found = (one: boolean) => renderToStaticMarkup(<FoundDialog m={{ ...model, outcome }} one={one} onClose={() => {}} />);
  expect(found(true)).not.toMatch(/On the card|In RAM/);
  expect(found(false)).toMatch(/On the card.*In RAM/s);
});

test("llama.cpp says what to do next", () => {
  const show = (more: Partial<LocalEngine>) => renderToStaticMarkup(<EngineCard e={{ ...engine, ...more }} wish="auto" held={false} inside={false} />);
  expect(show({})).toContain("For NVIDIA cards · CUDA0: a card");
  expect(show({ state: "missing", there: null })).toContain("For NVIDIA cards, 600 MB. Free, MIT licence.");
  expect(show({ state: "old", there: null, old: "b0" })).toContain("Bring it up to date");
  const work = show({ state: "missing", there: null, work: { name: "For NVIDIA cards", size: 600 * 1024 ** 2, done: 150 * 1024 ** 2, waits: null } });
  expect(work).toContain("150 MB of 600 MB");
  expect(work).not.toContain("Install it");
});

test("a Mac has a second program, and its models show only what that one knows", () => {
  const apple: NonNullable<LocalView["other"]> = { ...engine, runs: "mlx", there: { build: "macos-26", name: "For macOS 26 and newer", card: true, devices: ["Apple M1 (5.3 GB)"] }, first: "macos-26", choices: [{ ...engine.choices[0], id: "macos-26", name: "For macOS 26 and newer" }] };
  const show = (more: Partial<LocalEngine>) => renderToStaticMarkup(<EngineCard e={{ ...apple, ...more }} wish="auto" held={false} inside program={beside("/local", "mlx")} />);
  expect(show({})).toContain("For macOS 26 and newer · Apple M1 (5.3 GB)");
  expect(show({ state: "missing", there: null })).toContain("Made by Apple for its own chips");
  expect(show({ state: "missing", there: null }), "there is nothing to choose or to remove").not.toContain("More for MLX");
  const old = show({ state: "missing", there: null, first: null, choices: [], lacks: "MLX needs macOS 15 or newer." });
  expect(old).toContain("macOS 15 or newer");
  expect(old).not.toContain("Install it");

  const theirs = { runs: "mlx" as const, title: "Tea 9B MLX 4bit" };
  const buttons = (html: string) => html.match(/<button[^>]*disabled=""/g)?.length ?? 0;
  expect(card(theirs, { other: apple })).not.toContain("Optimize");
  expect(buttons(card(theirs, { other: apple, engine: { ...engine, state: "missing", there: null } })), "it does not need llama.cpp").toBe(0);
  expect(buttons(card(theirs, { other: { ...apple, state: "missing", there: null } })), "but MLX").toBe(1);
  const settings = (more: Partial<LocalModel>) => renderToStaticMarkup(<TuningDialog m={{ ...model, ...more }} one idle={10} onClose={() => {}} />);
  expect(settings(theirs)).toContain("How exactly it remembers");
  expect(settings(theirs)).not.toMatch(/Optimize|llama|Threads|graphics, processor/);
  expect(settings({})).toMatch(/Threads for writing/);
  expect(settings({}).match(/How exactly it remembers/g)).toHaveLength(1);

  const find = (v: Partial<LocalView>) => renderToStaticMarkup(<Find v={{ ...view, ...v }} bring={async () => true} />);
  expect(find({ other: apple })).toContain("For MLX");
  for (const none of [undefined, null, { ...apple, lacks: "MLX needs macOS 15 or newer." }]) expect(find({ other: none })).not.toContain("For MLX");
});

test("a PC with a chip by Intel has OpenVINO beside llama.cpp", () => {
  const intel: NonNullable<LocalView["other"]> = { ...engine, runs: "openvino", there: { build: "windows", name: "For Intel processors and graphics", card: false, devices: ["Intel UHD Graphics 770"] }, first: "windows", choices: [{ ...engine.choices[0], id: "windows", card: false }] };
  const show = (more: Partial<LocalEngine>) => renderToStaticMarkup(<EngineCard e={{ ...intel, ...more }} wish="auto" held={false} inside program={beside("/local", "openvino")} />);
  expect(show({})).toContain("For Intel processors and graphics · Intel UHD Graphics 770");
  expect(show({ state: "missing", there: null })).toMatch(/Made by Intel for its own processors and graphics.*published for OpenVINO/);

  const theirs = { runs: "openvino" as const, title: "Tea 9B OpenVINO int4", fit: "ram" as const, facts: { ...facts, sees: true } };
  const shown = card(theirs, { other: intel });
  expect(shown).toContain("Runs from RAM");
  expect(shown).toContain("Sees pictures");
  expect(shown).not.toMatch(/Optimize|Without a card/);
  const settings = renderToStaticMarkup(<TuningDialog m={{ ...model, ...theirs }} one={false} idle={10} onClose={() => {}} />);
  expect(settings).toContain("Only the processor works");
  expect(settings).toContain("OpenVINO counts in whole GB");
  expect(settings).not.toMatch(/Optimize|llama|Threads|How exactly|MLX|Mac/);

  const find = renderToStaticMarkup(<Find v={{ ...view, other: intel }} bring={async () => true} />);
  expect(find).toContain("For OpenVINO");
  expect(find).not.toContain("For MLX");
  // What runs with one of them never falls back to the state of the other.
  expect([engineOf({ engine, other: intel }, "openvino"), engineOf({ engine, other: intel }, "mlx"), engineOf({ engine, other: null }, "llama")]).toEqual([intel, null, engine]);

  const laptop = { ...view.machine, cards: [], built_in: [{ name: "Intel(R) Arc(TM) 140V GPU (16GB)", maker: "intel" }] };
  expect(builtIn({ machine: laptop, other: intel })?.name).toContain("140V");
  expect([builtIn({ machine: laptop, other: null }), builtIn({ machine: { ...laptop, cards: [{ name: "Arc B580", memory: 12 * GB, free: null, shared: false, driver: "", busy: null }] }, other: intel }), builtIn({ machine: { ...laptop, built_in: undefined }, other: intel })]).toEqual([undefined, undefined, undefined]);
});

const more = (runs: OtherEngine["runs"], change: Partial<LocalEngine> = {}): OtherEngine => ({ ...engine, runs, choices: [{ ...engine.choices[0], id: runs }], first: runs, ...change });

test("Strata has a list of its own, and its models show only what it knows", () => {
  const one = (id: string, change: Partial<StrataModel> = {}): StrataModel => ({
    ...{ id, title: `Large Strata ${id}`, name: "Large", label: id, about: "Quick", size: 12 * GB, licence: "Apache-2.0", page: "https://example.com", place: `strata/${id}/savonius.json`, here: false, need: { all: 14 * GB, core: 5 * GB, experts: true }, fit: "shared" },
    ...change,
  });
  const show = (strata: StrataModel[] | undefined, change: Partial<LocalView> = {}) => renderToStaticMarkup(<ForStrata v={{ ...view, strata, more: [more("strata")], ...change }} bring={async () => true} />);
  expect([show(undefined), show([])], "a PC with an earlier version, and one without a card").toEqual(["", ""]);
  const html = show([one("S"), one("M", { fit: "too_large" }), one("L", { here: true })]);
  expect(html).toMatch(/12 GB to bring · needs about 14 GB of memory · licence Apache-2.0/);
  expect(html).toMatch(/Too large for this computer.*Is there|Is there.*Too large for this computer/);
  expect(show([one("S", { fit: "slow" })])).toContain("from the drive");
  const coming = { id: "d", repo: "strata", name: "Large Strata S", size: GB, state: "loading" as const, problem: null };
  expect(show([one("S")], { downloads: [coming] })).toContain("On its way");
  expect(show([one("S")], { downloads: [{ ...coming, name: "Large Strata M" }] }), "only the one that is meant").not.toContain("On its way");
  const old = show([one("S")], { more: [more("strata", { state: "missing", there: null, lacks: "Strata needs macOS 15 or newer." })] });
  expect(old).toContain("macOS 15");
  expect(old.match(/<button[^>]*disabled=""/g)).toHaveLength(1);

  const theirs = { runs: "strata" as const, runner: "strata" as const, title: "Large Strata S" };
  const shown = card(theirs, { more: [more("strata")], engine: { ...engine, state: "missing", there: null } });
  expect(shown).not.toMatch(/Optimize|disabled=""/);
  expect(card(theirs, { more: [more("strata", { state: "missing", there: null })] })).toContain('disabled=""');
  const settings = renderToStaticMarkup(<TuningDialog m={{ ...model, ...theirs }} one={false} idle={10} choice onClose={() => {}} />);
  expect(settings).toContain("makes the model ready again");
  expect(settings).not.toMatch(/RAM for chats|How exactly|Optimize|llama|Threads|Betelgeuse/);
});

test("the user says which of two programs runs a file", () => {
  const settings = (choice: boolean, engine?: Tuning["engine"]) => renderToStaticMarkup(<TuningDialog m={{ ...model, tuning: { ...tuning, engine } }} one={false} idle={10} choice={choice} onClose={() => {}} />);
  expect(settings(true)).toContain("Which program runs it");
  expect(settings(false)).not.toContain("Betelgeuse");
  expect(settings(false, "betelgeuse"), "it is gone, and the user can choose the other one").toContain("Which program runs it");
  const v = { more: [more("strata"), more("betelgeuse")] };
  expect(card({ runner: "llama" }, v)).toContain("Optimize");
  expect(card({ runner: "llama" }, v)).not.toContain("Betelgeuse");
  const other = card({ runner: "betelgeuse" }, { ...v, engine: { ...engine, state: "missing", there: null } });
  expect(other).toContain("Betelgeuse");
  expect(other).not.toMatch(/Optimize|disabled=""/);
  const about = (runs: OtherEngine["runs"]) => renderToStaticMarkup(<EngineCard e={more(runs, { state: "missing", there: null })} wish="auto" held={false} inside={false} program={beside("/local", runs)} />);
  expect(about("betelgeuse")).toContain("made for the RTX 30 series");
  expect(about("strata")).toContain("larger than the memory of a card");
});

test("a model for speech is no broken model that answers", () => {
  const problem = "This one writes down what you say.";
  const half = { label: "", path: "maker/tea/sound.gguf", size: GB / 2 };
  const show = (part: "listener" | "reader", more: Partial<LocalModel> = {}) => renderToStaticMarkup(<SmallCard m={{ ...model, title: "Ear", problem, ...more, facts: { ...facts, part } }} all={[{ ...model, id: "other", eyes: [half] }]} />);
  expect(show("listener")).toContain("Writes down what you say");
  expect(show("reader")).toContain("Reads answers aloud");
  for (const html of [show("listener"), show("reader")]) {
    expect(html).toContain('href="/settings/voice"');
    expect(html).toContain("Delete Ear");
    expect(html).not.toMatch(/Optimize|Load it|text-bad/);
  }
  expect(show("reader", { coming: true })).not.toContain("Delete");
  // With its second file, unless another model needs that one as well.
  expect(show("listener", { eyes: [{ ...half, path: "maker/ear/sound.gguf" }] })).toContain("5.5 GB");
  expect(show("listener", { eyes: [half] })).toContain("5 GB");
});

test("a card that llama.cpp does not find is not passed over in silence", () => {
  const there = { build: "cpu", name: "Without a graphics card", card: false, devices: [] };
  const show = (wish: string, card?: string, more: Partial<LocalEngine> = {}, inside = false) => renderToStaticMarkup(<EngineCard e={{ ...engine, there, ...more }} wish={wish} held={false} card={card} inside={inside} />);
  expect(show("auto", "RTX 3080 Ti")).toContain("did not find the RTX 3080 Ti");
  expect(show("cpu", "RTX 3080 Ti"), "the user wants it so").not.toContain("did not find");
  expect(show("auto"), "there is no card").not.toContain("did not find");
  expect(show("auto", "RTX 3080 Ti", { there: engine.there })).not.toContain("did not find");
  expect(show("auto", "RTX 3080 Ti")).toContain("newest driver");
  expect(show("auto", "Apple M1", {}, true), "a Mac has no driver to look for").not.toContain("driver");
});

test("the way to a missing part of Windows can be clicked, and no other address", () => {
  const show = (text: string) => renderToStaticMarkup(<Wrong text={text} />);
  expect(show("Install it, then try again: https://aka.ms/vc14/vc_redist.x64.exe")).toContain('href="https://aka.ms/vc14/vc_redist.x64.exe"');
  expect(show("error in https://example.com/x, see https://aka.ms.example.com/y")).not.toContain("href");
});

test("the best models come first, and one that is on its way cannot be ordered twice", () => {
  const pick = (id: string, more: Partial<LocalPick>): LocalPick => ({
    ...{ id, name: id, about: "", repo: `maker/${id}`, licence: "Apache-2.0", files: [], eyes: null, helper: null, facts, size: GB, need, fit: "card", best: null, here: false, page: "https://example.com" },
    ...more,
  });
  const picks = [pick("other", {}), pick("huge", { fit: "too_large" }), pick("small", { best: "quick" }), pick("good", { best: "overall", fit: "shared" })];
  const show = (more: Partial<LocalView>) => renderToStaticMarkup(<Recommended v={{ ...view, picks, ...more }} bring={async () => true} />);
  expect(show({})).toContain("Best for this computer");
  expect(show({})).toContain("Too large for this computer");
  expect(show({})).not.toContain("On its way");
  expect(show({ downloads: [{ id: "d", repo: "maker/good", name: "good", size: GB, state: "waiting", problem: null }] })).toContain("On its way");
  expect(show({ picks: [picks[1]] })).toContain("None of the models in this list runs on this computer");
  // The same list for another PC of the user speaks of that one.
  const there = at(<Recommended v={{ ...view, picks }} bring={async () => true} />);
  expect(there).toContain("Models that fit BEDROOM");
  expect(there).toContain("Best for BEDROOM");
  expect(there).toContain("Too large for BEDROOM");
  expect(there).not.toContain("this computer");
});

test("Optimize on another PC says where, and leads to no setting of this one", () => {
  const dialog = <OptimizeDialog m={model} minutes={10} onClose={() => {}} />;
  const here = renderToStaticMarkup(dialog);
  expect(here).toContain("no model on this computer answers");
  expect(here).toContain('href="/settings/this-pc"');
  const there = at(dialog);
  expect(there).toContain("no model on BEDROOM answers");
  expect(there).not.toMatch(/this-pc|this computer/);
});
