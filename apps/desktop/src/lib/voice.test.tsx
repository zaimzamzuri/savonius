import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { SetUpDialog } from "../pages/chat/voice";
import { VoiceModels } from "../pages/voice";
import { Problem } from "./api";
import type { LocalDownload, LocalEngine, Settings, State, VoiceModel, VoiceView } from "./types";
import { engines, languages, readsAloud, wakeReader, whyNot } from "./voice";

const MB = 1024 ** 2;
const one = (id: string, does: VoiceModel["does"], size: number, more: Partial<VoiceModel> = {}): VoiceModel => ({
  ...{ id, does, name: `The ${id}`, about: `About ${id}.`, licence: "apache-2.0", size: size * MB, page: "https://example.com", languages: ["en"], speakers: [{ id: "a", name: "Ann" }] },
  ...{ speed: true, card: false, fits: true, here: false, ready: false, file: null, coming: null },
  ...more,
});
const engine: LocalEngine = {
  ...{ state: "missing", there: null, old: null, first: "cuda", version: "b1", released: "2026-12-24", licence: "MIT", page: "https://example.com", work: null, problem: null },
  choices: [{ id: "cuda", name: "For NVIDIA cards", size: 600 * MB, card: true, fits: true }],
};
const models = [one("ear", "listen", 900, { languages: ["en", "ms"] }), one("large", "listen", 2000), one("english", "read", 200), one("world", "read", 3000, { languages: ["en", "ms"] })];
/** As the engine tells it: a model is ready when it is there and llama.cpp is too, on the PC that does it. */
const view = (more: Partial<VoiceView> = {}, change: Record<string, Partial<VoiceModel>> = {}): VoiceView => {
  const v: VoiceView = { models: [], listens: "ear", reads: "english", engine: { state: "ready" }, places: {}, ...more };
  v.models = models.map((m) => {
    const now = { ...m, ...change[m.id] };
    return { ...now, ready: now.here && (v.places[m.does]?.engine ?? v.engine).state === "ready" };
  });
  return v;
};
const usual: Settings["voice"] = { listens: "", reads: "", language: "", speaker: "", speed: 1, aloud: "speaking", microphone: "" };
const HERE = { ear: { here: true, file: "ear:q8" }, english: { here: true, file: "english:f16" } };
const coming = (more: Partial<LocalDownload>): LocalDownload => ({ id: "d", repo: "x", name: "x", size: 900 * MB, state: "loading", problem: null, done: 300 * MB, speed: null, waits: null, ...more });

const dialog = (v: VoiceView, voice = usual) => renderToStaticMarkup(<SetUpDialog v={v} state={{ desktop: true } as State} voice={voice} onWait={() => {}} onClose={() => {}} />);

test("one click brings all of it, and says how much that is", () => {
  const all = dialog(view({ engine }));
  expect(all).toContain("Your voice stays here");
  expect(all).toContain("Get it (1.7 GB)");
  expect(all).toContain("comes along: 600 MB");
  expect(dialog(view()), "llama.cpp is here").toContain("Get it (1.1 GB)");
  expect(dialog(view({}, { ear: HERE.ear })), "only what is missing").toContain("Get it (200 MB)");
  expect(dialog(view({}, HERE))).toContain("Start speaking");
  expect(dialog(view({}, HERE))).not.toContain("Get it");
});

test("whoever speaks another language is offered a voice that knows it", () => {
  const malay = { ...usual, language: "ms" };
  const chosen = /<option value="world" selected/;
  expect(dialog(view(), malay)).toMatch(chosen);
  expect(dialog(view())).not.toMatch(chosen);
  expect(dialog(view({}, { world: { fits: false } }), malay), "not one that cannot run here").not.toMatch(chosen);
  expect(dialog(view({}, { english: HERE.english }), malay), "nor a second one, if one is here").not.toMatch(chosen);
});

test("it shows how much has arrived, and what went wrong", () => {
  const loads = dialog(view({ engine: { ...engine, work: { name: "x", size: 600 * MB, done: 60 * MB, waits: null } } }, { ear: { coming: coming({}) } }));
  expect(loads).toContain("60 MB of 600 MB");
  expect(loads).toContain("300 MB of 900 MB");
  expect(loads).toContain("Close, it goes on");
  expect(loads).not.toContain("Get it");
  const broken = dialog(view({}, { ear: { coming: coming({ state: "failed", problem: "The drive is full." }) } }));
  expect(broken).toContain("The drive is full.");
  expect(broken).toContain("Try again");
});

test("the settings show what is used, what is here and what can be brought", () => {
  const show = (v: VoiceView) => renderToStaticMarkup(<VoiceModels v={v} />);
  const usual = show(view({}, HERE));
  expect(usual.match(/In use/g)).toHaveLength(2);
  expect(usual.match(/Get it/g)).toHaveLength(2);
  expect(usual).not.toContain("Use it");
  expect(show(view({}, { ...HERE, world: { here: true, file: "w" } }))).toContain("Use it");
  expect(show(view()), "nothing is here").not.toMatch(/In use|Delete/);
  expect(show(view({ engine }, HERE))).toContain("llama.cpp, which runs these models, is not on this computer.");
  expect(show(view({ engine }))).not.toContain("is not on this computer.");
  const small = show(view({}, { world: { fits: false, card: true } }));
  expect(small).toContain("does not have enough graphics memory to spare");
  expect(show(view({}, { ear: { coming: coming({}) } }))).toContain("300 MB of 900 MB");
});

test("another PC of the user may do one of the two, and then it is the one that is spoken of", () => {
  const show = (v: VoiceView) => renderToStaticMarkup(<VoiceModels v={v} />);
  const there = (its: VoiceView["engine"]) => ({ places: { read: { id: "pc_1", name: "BEDROOM", engine: its } } });
  const small = { world: { fits: false, card: true } };
  const settings = show(view(there(engine), { ...HERE, ...small }));
  expect(settings).toContain('<a href="/pcs/work">BEDROOM</a>');
  expect(settings).toContain("is not on BEDROOM.");
  expect(settings).not.toContain("is not on this computer.");
  expect(settings).toContain("BEDROOM does not have enough graphics memory to spare");
  const missing = (v: VoiceView) => engines(v).map((e) => e.at.id);
  expect(missing(view({ engine, ...there(engine) }))).toEqual([null, "pc_1"]);
  expect(missing(view({ engine })), "one PC does both, and needs it once").toEqual([null]);
  expect(missing(view({ engine, ...there({ state: "ready" }) }))).toEqual([null]);
  const both = dialog(view({ engine, ...there(engine) }));
  expect(both).toContain("on this computer one writes down what you say, and on BEDROOM the other one reads");
  expect(both, "llama.cpp has to come to both").toContain("comes along: 1.2 GB");
  expect(dialog(view(there(engine), HERE)), "it is here, and not where it is needed").not.toContain("Start speaking");
  expect(dialog(view({ engine, places: { listen: { id: "pc_1", name: "BEDROOM", engine: { state: "ready" } }, read: { id: "pc_1", name: "BEDROOM", engine: { state: "ready" } } } }, HERE)), "this computer needs nothing for it").toContain("Start speaking");
});

test("answers are read aloud only if that is wanted and possible", () => {
  const wish = (aloud: Settings["voice"]["aloud"], v: VoiceView | undefined) => readsAloud({ ...usual, aloud }, v);
  expect(wish("always", view({}, HERE))).toBe(true);
  expect(wish("always", view()), "the voice is not here").toBe(false);
  expect(wish("always", view({ engine }, HERE)), "nor what runs it").toBe(false);
  expect(wish("always", undefined)).toBe(false);
  expect(wish("speaking", view({}, HERE)), "the microphone is off").toBe(false);
  expect(wish("never", view({}, HERE))).toBe(false);
});

test("the loudspeaker is there when the question is sent, and rests until there is an answer", () => {
  vi.useFakeTimers();
  const states: string[] = [];
  class Context {
    constructor() {
      states.push("made");
    }
    createGain = () => ({ connect: () => {}, gain: {} });
    suspend = () => states.push("rests");
  }
  vi.stubGlobal("AudioContext", Context);
  vi.stubGlobal("window", globalThis);
  vi.stubGlobal("fetch", () => Promise.reject(new Error("There is no engine here.")));
  wakeReader(view());
  expect(states, "nothing can be read").toEqual([]);
  wakeReader(view({}, HERE));
  expect(states, "at once, because an iPhone allows it only shortly after a tap").toEqual(["made"]);
  vi.advanceTimersByTime(2000);
  wakeReader(view({}, HERE));
  expect(states).toEqual(["made", "rests"]);
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

test("a refused microphone comes with the way to switch it on", () => {
  const why = (name: string, desktop = true) => whyNot(new DOMException("no", name), desktop) as Problem;
  expect(why("NotAllowedError").advice).toContain("Let desktop apps access your microphone");
  expect(why("NotAllowedError", false).advice).toContain("address bar");
  for (const name of ["NotFoundError", "NotReadableError", "NotSupportedError"]) expect(why(name).advice, name).not.toBe("");
  const other = new Error("Something else");
  expect(whyNot(other, true)).toBe(other);
  expect(languages(["ms", "en", "de"]).map((l) => l[1])).toEqual(["English", "German", "Malay"]);
});
