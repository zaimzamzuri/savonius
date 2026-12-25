import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { type Loudspeaker, type Message, Reader, type Reading, type Sound, messages, words } from "./aloud";

/** One second for each ten letters. */
const LETTERS = 10;
const file = (text: string) => new TextEncoder().encode(text).buffer as ArrayBuffer;

interface Played extends Sound {
  text: string;
}
let reader: Reader<Played>;
/** What was asked for, and what came out of the loudspeaker: from when to when, in seconds. */
let fetched: string[], played: { text: string; from: number; to: number }[], told: string[];
let [talking, onlyEnglish, broken] = [false, false, false];
let shown: Reading | null;
/** How long it takes to make a piece, in ms. */
let slow = 0;
const clock = () => performance.now() / 1000;
const speaker: Loudspeaker<Played> = {
  now: clock,
  open: async (sound) => {
    const text = new TextDecoder().decode(sound);
    return { text, seconds: text.length / LETTERS };
  },
  play: ({ text, seconds }, at) => played.push({ text, from: at, to: at + seconds }),
  soft: (on) => told.push(on ? "soft" : "loud"),
  stop: () => {
    played = played.filter((p) => p.from <= clock()).map((p) => ({ ...p, to: Math.min(p.to, clock()) }));
  },
};
beforeEach(() => {
  vi.useFakeTimers();
  [fetched, played, told, shown] = [[], [], [], null];
  [talking, onlyEnglish, broken, slow] = [false, false, false, 0];
  reader = new Reader<Played>(
    {
      say: async (text, signal) => {
        fetched.push(text);
        await new Promise((go) => setTimeout(go, slow));
        signal.throwIfAborted();
        if (broken) throw new Error("It broke.");
        return file(text);
      },
      talking: () => talking,
      onlyEnglish: () => onlyEnglish,
      strange: () => told.push("strange"),
      changed: (now, over) => {
        shown = now;
        if (over) told.push("over");
      },
      failed: (why) => told.push(String(why)),
    },
    () => speaker,
  );
});
afterEach(() => void vi.useRealTimers());

const after = (seconds: number) => vi.advanceTimersByTimeAsync(seconds * 1000);
const text = (text: string, done = false): Message[] => [{ text, done }];
const LONG = "This is a sentence that has more than one hundred letters, so that it is read as a piece of its own by the voice.";

test("an answer is read from its first sentence on, while it is still written", async () => {
  const tell = reader.begin("r", "c");
  tell(text("The kettle"), false);
  await after(1);
  expect(fetched).toEqual([]);
  tell(text("The kettle is too hot. It"), false);
  await after(0);
  expect(played.map((p) => p.text)).toEqual(["The kettle is too hot."]);
  expect(shown).toEqual({ run: "r", place: "c" });
  tell(text("The kettle is too hot. It should wait for two minutes.", true), true);
  await after(20);
  expect(played.map((p) => p.text)).toEqual(["The kettle is too hot.", "It should wait for two minutes."]);
  expect(played[1].from, "one after the other, with a short pause").toBeGreaterThan(played[0].to + 0.1);
  expect(shown).toBeNull();
  expect(told).toEqual(["over"]);
});

test("little is made before it is its turn", async () => {
  reader.begin("r", "c")(text(Array(12).fill(LONG).join(" "), true), true);
  await after(1);
  // The first piece is short, and there are ten seconds of sound in store.
  const [n, sound] = [fetched.length, fetched.join("").length / LETTERS];
  expect(n).toBeLessThan(4);
  expect(sound).toBeGreaterThan(10);
  await after(12);
  expect(fetched.length).toBeGreaterThan(n);
  expect(fetched.length).toBeLessThan(6);
  reader.stop();
  const made = fetched.length;
  await after(60);
  expect(fetched.length, "nothing more after somebody stopped it").toBe(made);
  expect(Math.max(...played.map((p) => p.to))).toBeLessThan(14);
  expect([shown, told]).toEqual([null, ["over"]]);
});

test("a piece that is still being made when it is stopped is never heard", async () => {
  slow = 500;
  reader.begin("r", "c")(text("The kettle is too hot.", true), true);
  await after(0.2);
  reader.stop();
  await after(5);
  expect([fetched.length, played.length, told]).toEqual([1, 0, ["over"]]);
  // Nor does an earlier answer speak into the next one.
  const first = reader.begin("one", "c");
  first(text("This is the first of the answers."), false);
  await after(0.2);
  const second = reader.begin("two", "c");
  second(text("This is the second of the answers.", true), true);
  first(text("This is the first of the answers. It goes on.", true), true);
  await after(20);
  expect(played.map((p) => p.text)).toEqual(["This is the second of the answers."]);
});

test("it waits until nobody speaks any more", async () => {
  talking = true;
  reader.begin("r", "c")(text("The kettle is too hot.", true), true);
  await after(3);
  expect([fetched.length, played.length]).toEqual([1, 0]);
  talking = false;
  await after(0.2);
  expect(played.length).toBe(1);
});

test("half an answer that is thrown away is not read twice, and the next one is", async () => {
  const tell = reader.begin("r", "c");
  tell(text("The first model says this. And then it"), false);
  await after(1);
  // It failed, and another one answers.
  tell(text(""), false);
  await after(1);
  tell(text("The second model has another opinion on it. That is", false), false);
  await after(1);
  tell(text("The second model has another opinion on it. That is all.", true), true);
  await after(30);
  expect(played.map((p) => p.text)).toEqual(["The first model says this.", "The second model has another opinion on it.", "That is all."]);
});

test("every message of an agent is read, also a short one that ends without a mark", async () => {
  const tell = reader.begin("r", "c");
  tell([{ text: "Let me look at the files", done: true }], false);
  await after(1);
  expect(played.length).toBe(1);
  await after(5);
  expect(shown, "it is quiet, so there is nothing to stop").toBeNull();
  expect(told).toEqual([]);
  tell([{ text: "Let me look at the files", done: true }, { text: "There are two of them.", done: true }], true);
  await after(10);
  expect(played.map((p) => p.text)).toEqual(["Let me look at the files.", "There are two of them."]);
});

test("a voice that knows only English keeps quiet in every other language", async () => {
  onlyEnglish = true;
  reader.begin("r", "c")(text("Cerek itu terlalu panas dan anda tidak boleh sentuh.\n\nThis is the English part of the answer.", true), true);
  await after(20);
  expect(played.map((p) => p.text)).toEqual(["This is the English part of the answer."]);
  expect(told).toEqual(["strange", "over"]);
});

test("a failure is told once and ends the reading", async () => {
  broken = true;
  reader.begin("r", "c")(text(`${LONG} ${LONG}`, true), true);
  await after(20);
  expect([fetched.length, played.length]).toEqual([1, 0]);
  expect(told).toEqual(["Error: It broke.", "over"]);
});

test("it stops when another chat is opened, and not in the same one", async () => {
  reader.begin("r", "c")(text(LONG, true), true);
  await after(1);
  reader.leave("c");
  expect(shown).not.toBeNull();
  reader.leave("d");
  expect(shown).toBeNull();
});

test("the last words are known for a moment longer, because their echo comes back", async () => {
  expect(reader.lately(5)).toBeNull();
  reader.begin("r", "c")(text("one two three four five six seven eight nine ten eleven twelve.", true), true);
  await after(2);
  expect(reader.lately(1)).toContain("two three");
  expect(reader.lately(1), "what comes later is not known yet").not.toContain("twelve");
  await after(10);
  expect(shown).toBeNull();
  await after(1);
  expect(reader.lately(0.5)).toBeNull();
  expect(reader.lately(8)).toContain("twelve");
  await after(20);
  expect(reader.lately(8)).toBeNull();
  // Somebody interrupts. The rest was never heard.
  reader.begin("r", "c")(text("one two three four five six seven eight nine ten eleven twelve.", true), true);
  await after(2);
  reader.stop();
  await after(0.5);
  expect(reader.lately(2)).toContain("three");
  expect(reader.lately(20)).not.toContain("twelve");
});

test("the messages of a run become one text each", () => {
  const main = { text: "", from: 0, thinking: 0, route: null, stored: null };
  let all = messages([], { main: { ...main, text: "Let me" }, done: false }, "text_delta");
  all = messages(all, { main: { ...main, text: "Let me look.\r\n", stored: "m1" }, done: false }, "message_completed");
  expect(all).toEqual([{ text: "Let me look.\n", done: true }]);
  all = messages(all, { main, done: false }, "message_started");
  all = messages(all, { main: { ...main, text: "Two" }, done: false }, "text_delta");
  expect(all).toEqual([{ text: "Let me look.\n", done: true }, { text: "Two", done: false }]);
  expect(messages(all, { main: { ...main, text: "Two" }, done: true }, "run_cancelled").at(-1)?.done, "whatever comes of it").toBe(true);
  // Another model takes over before anything was written.
  expect(messages([{ text: "", done: false }], { main, done: false }, "message_started")).toEqual([{ text: "", done: false }]);
});

test("the silence around the words is left out", () => {
  const rate = 1000;
  const sound = new Float32Array(3000);
  sound.fill(0.2, 400, 2400);
  const [from, to] = words(sound, rate);
  expect(from).toBeCloseTo(0.35);
  expect(to).toBeCloseTo(2.5);
  expect(words(new Float32Array(100), rate)[1], "nothing but silence").toBeLessThanOrEqual(0.1);
});
