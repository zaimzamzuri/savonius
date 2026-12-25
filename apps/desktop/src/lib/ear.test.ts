import { beforeEach, expect, test } from "vitest";
import { type Around, Ear, PIECE, RATE, join, recording, whose } from "./ear";

const seconds = (n: number) => Math.round((n * RATE) / PIECE);
/** 32 ms of a tone that is so loud, or of the soft noise of a room. */
const piece = (level: number) => Float32Array.from({ length: PIECE }, (_, i) => level * Math.sin(i / 3) * Math.SQRT2);
const [VOICE, ROOM] = [0.1, 0.0004];
/** Between two syllables. */
const GAP = 0.004;

let ear: Ear;
/** What was handed over, asked about (in seconds) and told, in this order. */
let said: string[], asked: number[], told: string[];
/** What is read aloud. */
let read: string | null;
let answers: ((text: string | Error) => void)[];
const around: Around = {
  hear: (sound) => new Promise((good, bad) => {
    asked.push(Math.round((((sound.size - 44) / 2 / RATE) * 10)) / 10);
    answers.push((t) => (typeof t === "string" ? good(t) : bad(t)));
  }),
  place: () => "a",
  said: (place, text) => said.push(`${place}: ${text}`),
  changed: () => {},
  failed: () => told.push("failed"),
  read: () => read,
  soft: (on) => told.push(on ? "soft" : "loud"),
  hush: () => told.push("hush"),
};
beforeEach(() => {
  [said, asked, told, answers, read] = [[], [], [], [], null];
  ear = new Ear(around);
});
const hears = async (level: number, time: number) => {
  for (let i = 0; i < seconds(time); i++) ear.take(piece(level >= VOICE && i % 10 > 7 ? GAP : level));
  await null;
};
const answer = async (text: string | Error) => {
  answers.shift()!(text);
  for (let i = 0; i < 5; i++) await null;
};

test("words come while somebody speaks, and the phrase is over after a pause", async () => {
  await hears(ROOM, 2);
  expect(asked).toEqual([]);
  await hears(VOICE, 0.9);
  expect(asked, "too early to know the language").toEqual([]);
  await hears(VOICE, 0.4);
  expect(asked).toEqual([1.3]);
  await answer("Make the");
  expect(ear.heard("a")).toBe("Make the");
  expect(ear.heard("b")).toBe("");
  await hears(VOICE, 0.9);
  await answer("Make the header");
  await hears(ROOM, 0.7);
  expect(asked.length, "at the pause it is looked at as a whole").toBe(3);
  await answer("Make the header green.");
  await hears(ROOM, 0.8);
  expect(said).toEqual([]);
  await hears(ROOM, 0.3);
  expect(said).toEqual(["a: Make the header green."]);
  expect([ear.heard("a"), asked.length], "nothing new, so nobody is asked again").toEqual(["", 3]);
});

test("a short pause does not cut a sentence, and a click is no word", async () => {
  await hears(ROOM, 1);
  await hears(VOICE, 1);
  await hears(ROOM, 1);
  await answer("Make it");
  await hears(VOICE, 1);
  await hears(ROOM, 0.7);
  await answer("Make it green.");
  await answer("Make it green.");
  await hears(ROOM, 1);
  expect(said).toEqual(["a: Make it green."]);
  const before = asked.length;
  await hears(VOICE, 0.1);
  await hears(ROOM, 2);
  expect([asked.length, said.length]).toEqual([before, 1]);
});

test("the noise of a fan is not taken for a voice for long", async () => {
  await hears(0.02, 12);
  await answer("");
  await answer("").catch(() => {});
  expect(asked.length).toBeLessThanOrEqual(2);
  expect(said).toEqual([]);
  // Somebody who speaks beside it is heard.
  await hears(VOICE, 1.4);
  expect(answers.length).toBe(1);
});

test("before a message is sent, its last words are waited for", async () => {
  await hears(ROOM, 1);
  await hears(VOICE, 1.2);
  await answer("Make it");
  await hears(VOICE, 0.3);
  let done = false;
  const wait = ear.finish().then(() => (done = true));
  await hears(ROOM, 0);
  expect(done).toBe(false);
  await answer("Make it green.");
  await wait;
  expect(said).toEqual(["a: Make it green."]);
  // With nothing on its way nobody waits, and the same sound is not asked about for ever.
  await ear.finish();
  expect(answers.length).toBe(0);
});

test("when the user changes the words, only what is said after them is new", async () => {
  await hears(ROOM, 1);
  await hears(VOICE, 1.2);
  await answer("Make it gren");
  await hears(VOICE, 0.8);
  ear.taken("a");
  expect(ear.heard("a")).toBe("");
  await answer("Make it gren please");
  expect(ear.heard("a"), "the old question no longer counts").toBe("");
  await hears(ROOM, 0.7);
  await answer("please.");
  await hears(ROOM, 1.1);
  expect(said).toEqual(["a: please."]);
  expect(asked.at(-1)!).toBeLessThan(2);
});

test("somebody who does not pause is written down in parts", async () => {
  await hears(ROOM, 1);
  await hears(VOICE, 23);
  // Between two words it is a little quieter.
  await hears(0.002, 0.13);
  await hears(VOICE, 2.2);
  while (answers.length) await answer("one two.");
  expect(said, "nobody paused there, so there is no full stop").toEqual(["a: one two"]);
  expect(asked.at(-2), "it is cut at the quietest place").toBeCloseTo(23.3, 0);
  expect(ear.heard("a")).toBe("one two.");
  // After a long time a breath is enough.
  said = [];
  await hears(VOICE, 14);
  await hears(ROOM, 0.3);
  while (answers.length) await answer("three four.");
  expect(said).toEqual(["a: three four."]);
});

test("when it cannot be written down, the words so far stay and the user is told", async () => {
  await hears(ROOM, 1);
  await hears(VOICE, 1.2);
  await answer("Make it");
  await hears(VOICE, 0.8);
  const wait = ear.finish();
  await answer(new Error("gone"));
  await wait;
  expect([said, told]).toEqual([["a: Make it"], ["failed"]]);
});

test("while signs are put together on the keyboard nothing changes", async () => {
  await hears(ROOM, 1);
  await hears(VOICE, 1);
  ear.hold(true);
  await hears(ROOM, 2);
  while (answers.length) await answer("Hello.");
  expect([ear.heard("a"), said]).toEqual(["", []]);
  ear.hold(false);
  expect(said).toEqual(["a: Hello."]);
});

test("the reading stops for a voice, but not for its own echo or a cough", async () => {
  read = "The header is green now, and the button moved to the left.";
  await hears(ROOM, 1);
  await hears(VOICE, 1.2);
  expect(told, "quieter at the first sound").toEqual(["soft"]);
  await answer("and the button");
  expect([told.at(-1), ear.heard("a")]).toEqual(["loud", ""]);
  await hears(VOICE, 1.5);
  expect([told.length, answers.length], "the echo is known now").toEqual([2, 0]);
  await hears(ROOM, 2);

  // Louder than the echo.
  await hears(VOICE * 3, 1.2);
  await answer("");
  expect(told.at(-1), "not clear yet").toBe("soft");
  await hears(ROOM, 0.7);
  await answer("");
  expect(told.at(-1), "it was a cough").toBe("loud");
  await hears(ROOM, 2);
  await hears(VOICE * 3, 1.2);
  await answer("No, make it");
  expect([told.at(-1), ear.heard("a")]).toEqual(["hush", "No, make it"]);
  expect(said).toEqual([]);
});

test("one word can be the answer to what is being read", async () => {
  read = "Shall I make it green or blue?";
  await hears(ROOM, 1);
  await hears(VOICE, 1.2);
  await answer("Green");
  expect(told).toEqual(["soft"]);
  await hears(ROOM, 0.7);
  if (answers.length) await answer("Green.");
  expect(told).toEqual(["soft", "hush"]);
  await hears(ROOM, 1);
  expect(said).toEqual(["a: Green."]);
});

test("whose words they are", () => {
  const read = "I can also change the footer, if you like.";
  expect(whose("also change the footer", read, false)).toBe("echo");
  expect(whose("make the header blue", read, false)).toBe("own");
  expect(whose("the footer", read, false)).toBe("unsure");
  expect(whose("stop", read, false)).toBe("own");
  expect(whose("", read, true)).toBe("noise");
  expect(whose("", read, false)).toBe("unsure");
});

test("the recording has the one form that the engine takes", async () => {
  const file = new DataView(await recording([Float32Array.of(0, 1, -1, 2)]).arrayBuffer());
  const text = (from: number, to: number) => String.fromCharCode(...new Uint8Array(file.buffer.slice(from, to)));
  expect([text(0, 4), text(8, 16), text(36, 40), file.byteLength]).toEqual(["RIFF", "WAVEfmt ", "data", 52]);
  expect([file.getUint32(4, true), file.getUint32(16, true), file.getUint32(24, true), file.getUint32(28, true), file.getUint32(40, true)]).toEqual([44, 16, 16000, 32000, 8]);
  expect([20, 22, 32, 34].map((at) => file.getUint16(at, true))).toEqual([1, 1, 2, 16]);
  expect([44, 46, 48, 50].map((at) => file.getInt16(at, true))).toEqual([0, 32767, -32767, 32767]);
});

test("sentences are put together as people write them", () => {
  expect(join("", "Hello.")).toBe("Hello.");
  expect(join("Hello.", "How are you?")).toBe("Hello. How are you?");
  expect(join("A line\n", "and one more")).toBe("A line\nand one more");
  expect(join("\u4f60\u597d\u3002", "\u5f00\u59cb\u5427\u3002")).toBe("\u4f60\u597d\u3002\u5f00\u59cb\u5427\u3002");
});
