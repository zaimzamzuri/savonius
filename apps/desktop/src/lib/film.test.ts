import { expect, test } from "vitest";
import { clipAt, clockOf, cropOf, doing, focusOf, heardAt, losesSides, nextStep, pulled, rowsOf, seconds, soundLong, startsOf, stepOf } from "./film";
import type { FilmClip, FilmCut, FilmFile, FilmSound } from "./types";

const clip = (id: string, from: number, to: number, more: Partial<FilmClip> = {}): FilmClip => ({ id, file: "a", from, to, volume: 100, focus: null, whole: false, ...more });
const file: FilmFile = {
  ...{ letter: "a", name: "beach.mp4", kind: "video", long: 10_000, width: 1920, height: 1080, sound: true, spoken: null, path: "", stills: 10, ready: true, problem: null, missing: false },
  scenes: [{ from: 0, to: 4_000, seen: "", focus: 20 }, { from: 4_000, to: 10_000, seen: "", focus: null }],
};
const song: FilmSound = { id: "s1", file: "b", at: 2_000, from: 1_000, to: null, volume: 50, fade: 1_000 };

test("times are written as people read them, and as the engine does", () => {
  expect([clockOf(0), clockOf(62_540), clockOf(59_960), clockOf(3_723_000, 0), clockOf(-5)]).toEqual(["0:00.0", "1:02.5", "1:00.0", "1:02:03", "0:00.0"]);
  expect([seconds(62_500), seconds(1_234.4)]).toEqual(["62.5", "1.234"]);
});

test("each moment belongs to one clip", () => {
  const clips = [clip("c1", 0, 1_000), clip("c2", 5_000, 7_000)];
  expect(startsOf(clips)).toEqual([0, 1_000]);
  expect([0, 999, 1_000, 3_000, 9_000].map((t) => clipAt(clips, t))).toEqual([0, 0, 1, 1, 1]);
  expect(clipAt([], 0)).toBe(-1);
});

test("a sound begins where it is put, becomes quiet at its end, and never outlasts the film", () => {
  const long = { ...file, letter: "b", long: 60_000 };
  expect(heardAt(song, long, 10_000, 1_999)).toBeNull();
  expect(heardAt(song, long, 10_000, 2_000)).toEqual({ at: 1_000, volume: 0.5 });
  expect(heardAt(song, long, 10_000, 9_500)).toEqual({ at: 8_500, volume: 0.25 });
  expect(heardAt(song, long, 10_000, 10_000)).toBeNull();
  expect(heardAt({ ...song, to: 3_000 }, long, 10_000, 4_000), "only a part of it").toBeNull();
  expect([soundLong(song, [long], 10_000), soundLong({ ...song, to: 3_000 }, [long], 10_000)]).toEqual([8_000, 2_000]);
});

test("what matters stays in view when the sides are cut off", () => {
  const tall = { width: 1080, height: 1920 };
  const middle = cropOf(1920, 1080, tall, 50);
  expect([middle.x, middle.y, middle.width, middle.height].map(Math.round)).toEqual([656, 0, 608, 1080]);
  expect([cropOf(1920, 1080, tall, 0).x, Math.round(cropOf(1920, 1080, tall, 100).x)], "never beyond the picture").toEqual([0, 1313]);
  expect([losesSides(file, tall), losesSides(file, { width: 1920, height: 1080 })]).toEqual([true, false]);
  expect([focusOf(clip("c1", 0, 9), file, 100), focusOf(clip("c1", 0, 9), file, 5_000), focusOf(clip("c1", 0, 9, { focus: 80 }), file, 100)]).toEqual([20, 50, 80]);
});

test("a border can be pulled as far as the file goes, and not over the other one", () => {
  const cut = { clips: [clip("c1", 2_000, 5_000), clip("c2", 0, 1_000)] } as FilmCut;
  const first = (edge: "from" | "to", by: number) => pulled(cut, "c1", edge, by, [file]).clips[0];
  expect([first("from", 500).from, first("from", -9_000).from, first("from", 9_000).from]).toEqual([2_500, 0, 4_900]);
  expect([first("to", 1_000).to, first("to", 90_000).to, first("to", -90_000).to]).toEqual([6_000, 10_000, 2_100]);
  expect(pulled(cut, "c1", "to", 90_000, [{ ...file, kind: "picture", long: 0 }]).clips[0].to, "a picture can stand as long as one likes").toBe(95_000);
  expect(pulled(cut, "c1", "from", 500, [file]).clips[1]).toBe(cut.clips[1]);
});

test("titles that stand at the same time get rows of their own, and the ruler has room for its times", () => {
  expect(rowsOf([{ from: 0, to: 5 }, { from: 2, to: 4 }, { from: 5, to: 9 }, { from: 6, to: 7 }])).toEqual([0, 1, 0, 1]);
  expect([stepOf(0.2), stepOf(0.05), stepOf(0.00001)]).toEqual([500, 2_000, 3_600_000]);
});

test("back and forward go to the next state that is kept", () => {
  const v = { film: { step: 3 }, steps: [0, 1, 3, 4].map((n) => ({ n, who: "you", what: "", at: 0 })) } as Parameters<typeof nextStep>[0];
  expect([nextStep(v, false), nextStep(v, true)]).toEqual([1, 4]);
  expect([nextStep({ ...v, film: { ...v.film, step: 0 } }, false), nextStep({ ...v, film: { ...v.film, step: 4 } }, true)]).toEqual([null, null]);
});

test("what goes on is said in words", () => {
  const name = (code: string) => ({ ms: "Malay" })[code] ?? code;
  expect(doing({ do: "prepare", file: "a" }, [file], name)).toBe("Getting beach.mp4 ready");
  expect(doing({ do: "translate", language: "ms" }, [file], name)).toBe("Translating into Malay");
});
