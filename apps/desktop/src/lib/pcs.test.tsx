// What the window says about the user's PCs: what each has, who does what, and how two get to know each other.

import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { PcCard, Rules } from "../pages/pcs";
import { Places } from "../pages/pcs/add";
import { Help } from "../pages/pcs/help";
import { Work } from "../pages/pcs/work";
import { HERE, OnPc, away, choices, hardware, models, routeOf, there, topicOf } from "./pcs";
import type { About, Capabilities, FoundPc, Helper, PcsView, State } from "./types";

const GB = 1024 ** 3;
const caps = (pictures: boolean) => ({ input: pictures ? ["text", "image"] : ["text"] }) as Capabilities;
const machine: About["machine"] = {
  ...{ system: "Windows 11", processor: { name: "", cores: 8, fast_cores: 8, threads: 16 }, memory: { total: 48 * GB, free: 20 * GB } },
  cards: [{ name: "NVIDIA GeForce RTX 4070", memory: 12 * GB, free: 10 * GB, shared: false, driver: "", busy: null }],
};
const about = (name: string, all: Record<string, boolean>, more: Partial<About> = {}): About => ({
  ...{ version: "0.6.0", name, awake: [], trying: null, machine },
  models: Object.entries(all).map(([id, pictures]) => ({ id, name: `The ${id}`, skip: null, caps: caps(pictures) })),
  ...more,
});
const helper = (more: Partial<Helper> = {}): Helper => ({ id: "pc_1", name: "BEDROOM", address: "192.168.1.20", created_at: 0, seen_at: 0, state: "on", why: null, about: about("BEDROOM", { tea: false, eyes: true }), ...more });
const view = (more: Partial<PcsView> = {}): PcsView => ({
  ...{ here: about("DESK", { small: false }), usual_name: "DESK", helpers: [helper()] },
  helping: { port: null, problem: null, code: null, main: null, addresses: null },
  ...more,
});
const state = (pcs: Partial<State["settings"]["pcs"]> = {}, more: Partial<State> = {}) =>
  ({
    ...{ desktop: true, far: false, admin: { here: "ask", on: [], asks: null } },
    settings: { pcs: { help: false, name: "", port: 47_643, work: {}, ...pcs }, routing: { own_computers: "last" }, desktop: { stay: true, autostart: true } },
    ...more,
  }) as State;

test("a PC is told by what does its work and by what is on it", () => {
  expect(hardware(machine)).toBe("RTX 4070, 10 GB free");
  expect(hardware({ ...machine, cards: [{ ...machine.cards[0], free: null }] }), "some cards do not tell it").toBe("RTX 4070, 12 GB");
  expect(hardware({ ...machine, cards: [] })).toBe("No graphics card, 20 GB RAM free");
  expect(hardware({ ...machine, cards: [{ ...machine.cards[0], name: "Apple M4", shared: true }] }), "it has no memory of its own").toBe("Apple M4, 20 GB of 48 GB free");
  expect(models(about("", {}))).toBe("No model yet");
  expect(models(about("", { a: true }))).toBe("1 model");
  expect(models(about("", { a: true, b: true }, { awake: ["a"] }))).toBe("2 models, 1 in memory");
  expect(models(about("", { a: true }, { trying: "Tea 9B" }))).toContain("Tea 9B");
});

test("each PC is asked at its own address, and its models have its name", () => {
  const at = there(helper());
  expect([at.base, topicOf(at), routeOf(at, "tea")]).toEqual(["/pcs/pc_1/local", "local:pc_1", "pc_1:tea"]);
  expect([HERE.base, topicOf(HERE), routeOf(HERE, "tea")]).toEqual(["/local", "local", "this-pc:tea"]);
});

test("work goes to a PC, to one model there, or wherever the app wants", () => {
  const names = (work: string, now = "") => choices(view(), work, now).map((c) => c[1]);
  expect(names("chat")).toEqual(["The app decides", "This computer, any model", "This computer: The small", "BEDROOM, any model", "BEDROOM: The tea", "BEDROOM: The eyes"]);
  expect(names("vision"), "only who can see gets pictures").toEqual(["The app decides", "BEDROOM, any model", "BEDROOM: The eyes"]);
  expect(choices(view(), "chat", "").map((c) => c[0])).toEqual(["", "this-pc", "this-pc:small", "pc_1", "pc_1:tea", "pc_1:eyes"]);
  // What is chosen is always shown, also when its file was deleted.
  expect(names("chat", "pc_1:old:q4").at(-1)).toBe("BEDROOM: old:q4, not there now");
  expect(names("vision", "this-pc").at(-1)).toBe("This computer, has no model for it");
  const gone = view({ helpers: [helper({ state: "off" })] });
  expect([away(gone, "pc_1:tea")?.name, away(gone, "this-pc"), away(gone, undefined), away(view(), "pc_1")]).toEqual(["BEDROOM", undefined, undefined, undefined]);
});

test("the page says who does what, and who is away", () => {
  const show = (v: PcsView, work = {}) => renderToStaticMarkup(<Work v={v} state={state({ work })} onAdd={() => {}} />);
  const chosen = show(view(), { review: "pc_1:tea", listen: "pc_1" });
  expect(chosen).toMatch(/<option value="pc_1:tea" selected="">BEDROOM: The tea/);
  expect(chosen.match(/selected=""/g), "nine kinds, small things, two for the voice, finding, and when").toHaveLength(14);
  expect(chosen).not.toContain("is away. Until");
  expect(show(view({ helpers: [helper({ state: "off" })] }), { review: "pc_1" })).toContain("BEDROOM is away. Until it is back, others do this.");
  expect(show(view({ helpers: [] })), "nobody else could listen").not.toContain("Reading aloud");
  expect(show(view({ here: about("DESK", {}), helpers: [] }))).toContain("None of your PCs has a model yet");
});

test("a card shows what a PC can do now, or that it is away", () => {
  const card = (h: Helper) => renderToStaticMarkup(<PcCard name={h.name} about={h.about} state={h.state} chosen={false} to={`/pcs/${h.id}`} />);
  expect(card(helper())).toContain("10 GB free");
  const off = card(helper({ state: "off" }));
  expect(off).toContain("Is away");
  expect(off, "that was yesterday").not.toContain("GB free");
  const here = renderToStaticMarkup(<PcCard here name="DESK" about={view().here} state="on" chosen to="/pcs" />);
  expect(here).toContain("This computer");
  expect(here).toContain('aria-current="page"');
});

test("one that shows a code is meant, and one that helps already is named", () => {
  const found: FoundPc[] = [{ name: "BEDROOM", address: "192.168.1.20", open: true, ours: false }, { name: "ATTIC", address: "192.168.1.21", open: false, ours: true }];
  const list = renderToStaticMarkup(<Places found={found} chosen="192.168.1.20" onPick={() => {}} />);
  expect(list.match(/shows a code/g)).toHaveLength(1);
  expect(list).toContain("192.168.1.21, helps this computer already");
  expect(list).toContain("Another address");
  expect(renderToStaticMarkup(<Places found={null} chosen="" onPick={() => {}} />), "nobody knows yet").not.toContain("None was found");
  expect(renderToStaticMarkup(<Places found={[]} chosen="" onPick={() => {}} />)).toContain("None was found so far");
});

test("a helper shows its code, whom it helps, and what to do when it is not found", () => {
  const show = (v: Partial<PcsView["helping"]>, s = state({ help: true })) => renderToStaticMarkup(<Help v={view({ helping: { port: 47_643, problem: null, code: null, main: null, addresses: ["192.168.1.20"], ...v } })} state={s} />);
  const off = show({ port: null, addresses: null }, state());
  expect(off).not.toMatch(/Show a code|Its address|Port/);
  expect(show({})).toContain("Show a code");
  const code = { text: "abcd-efgh-jkmn", until: Date.now() + 60_000, lost: false };
  expect(show({ code })).toContain("abcd-efgh-jkmn");
  expect(show({ code: { ...code, until: Date.now() - 1 } }), "it has run out").not.toContain("abcd-efgh-jkmn");
  const main = { name: "DESK", created_at: 0, seen_at: null, there: true };
  expect(show({ main })).toMatch(/DESK<\/span> uses the models of this computer.*It is connected now/);
  expect(show({ main: { ...main, there: false } })).toContain("It was never here.");
  expect(show({}), "the usual port needs no word").toContain(">192.168.1.20<");
  expect(show({ port: 50_000 })).toContain(">192.168.1.20:50000<");
  const taken = show({ port: null, problem: "Another program uses the port 47643.", addresses: null });
  expect(taken).toContain("Another program uses the port 47643.");
  expect(taken).toContain("<details open");
  expect(show({})).toContain("Let my network through");
  expect(show({}, state({ help: true }, { admin: { here: "none", on: [], asks: null } }))).not.toContain("Let my network through");
  expect(show({ code }, state({ help: true }, { far: true })), "a code is only shown on the PC itself").not.toContain("abcd");
});

test("the numbers of a PC are its own", () => {
  const rules = renderToStaticMarkup(
    <OnPc value={there(helper())}>
      <Rules local={{ folder: "", build: "auto", idle_minutes: 10, optimize_minutes: 25 }} />
    </OnPc>,
  );
  expect(rules).toContain('value="25"');
  expect(rules).toContain("Take a model out of the memory after");
});
