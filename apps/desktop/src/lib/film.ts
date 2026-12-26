// Cutting videos: what the parts of the editor share. A film is a row of clips, with titles and sounds over it. What is
// measured here is measured in the same way when the finished video is made.

import { post, remove } from "./api";
import { useData } from "./data";
import type { FilmClip, FilmCut, FilmEntry, FilmFile, FilmSound, FilmTask, FilmView } from "./types";

export const useFilm = (id: string | null) => useData<FilmView>(id ? `/films/${id}` : null, "films", "cutting");
export const useFilms = () => useData<FilmEntry[]>("/films", "films");

/** A change, as the engine takes it from models too. Times are texts such as "62.5". */
export type Wish = { do: string } & Record<string, unknown>;
export const change = (film: string, ...changes: Wish[]) => post<{ said: string[] }>(`/films/${film}/changes`, { changes });
export const begin = (film: string, task: FilmTask) => post(`/films/${film}/work`, task);
export const stop = (film: string, work: number) => remove(`/films/${film}/work/${work}`);

/** Milliseconds as the engine reads them. */
export const seconds = (ms: number) => String(Math.round(ms) / 1000);
/** 62500 is "1:02.5". */
export function clockOf(ms: number, digits = 1): string {
  const unit = 10 ** digits;
  const all = Math.round((Math.max(0, ms) / 1000) * unit);
  const s = all % (60 * unit);
  const minutes = Math.floor(all / (60 * unit));
  const [whole, rest] = [Math.floor(s / unit), s % unit];
  const hours = Math.floor(minutes / 60);
  const front = hours ? `${hours}:${String(minutes % 60).padStart(2, "0")}` : String(minutes);
  return `${front}:${String(whole).padStart(2, "0")}${digits ? `.${String(rest).padStart(digits, "0")}` : ""}`;
}

export const longOf = (c: Pick<FilmClip, "from" | "to">) => c.to - c.from;
export function startsOf(clips: FilmClip[]): number[] {
  let next = 0;
  return clips.map((c) => {
    const at = next;
    next += longOf(c);
    return at;
  });
}
/** The number of the clip that is seen at this moment. The last one also at the very end. -1: there is none. */
export function clipAt(clips: FilmClip[], time: number): number {
  const starts = startsOf(clips);
  for (let n = clips.length - 1; n >= 0; n--) if (starts[n] <= time) return n;
  return clips.length ? 0 : -1;
}

/** What is heard of a sound at this moment: where in its file, and how loud. Null: nothing. */
export function heardAt(s: FilmSound, file: Pick<FilmFile, "long">, film: number, time: number): { at: number; volume: number } | null {
  const long = Math.min(Math.min(s.to ?? file.long, file.long) - s.from, film - s.at);
  const inside = time - s.at;
  if (inside < 0 || inside >= long || s.volume <= 0) return null;
  const left = long - inside;
  const fades = s.fade > 0 && left < s.fade ? left / s.fade : 1;
  return { at: s.from + inside, volume: Math.min(1, (s.volume / 100) * fades) };
}
export const soundLong = (s: FilmSound, files: FilmFile[], film: number) => {
  const long = files.find((f) => f.letter === s.file)?.long ?? 0;
  return Math.max(0, Math.min(Math.min(s.to ?? long, long) - s.from, film - s.at));
};

/** The part of a picture that is seen when it has to fill another shape. `focus`: what stays in view, in percent. */
export function cropOf(width: number, height: number, to: { width: number; height: number }, focus: number) {
  const scale = Math.max(to.width / width, to.height / height);
  const [w, h] = [to.width / scale, to.height / scale];
  return { x: Math.max(0, Math.min((focus / 100) * width - w / 2, width - w)), y: (height - h) / 2, width: w, height: h };
}
/** Something is cut off at its sides, so it matters what stays in view. */
export const losesSides = (f: Pick<FilmFile, "width" | "height">, cut: Pick<FilmCut, "width" | "height">) => f.width / f.height > (cut.width / cut.height) * 1.01;
export const focusOf = (c: FilmClip, file: FilmFile, at: number) => c.focus ?? file.scenes.find((s) => at < s.to)?.focus ?? 50;

/** The film as it would be with another border of a clip, while the user still pulls at it. */
export function pulled(cut: FilmCut, id: string, edge: "from" | "to", by: number, files: FilmFile[]): FilmCut {
  const clips = cut.clips.map((c) => {
    if (c.id !== id) return c;
    const file = files.find((f) => f.letter === c.file);
    const end = file && file.kind !== "picture" ? file.long : Infinity;
    if (edge === "from") return { ...c, from: Math.round(Math.max(0, Math.min(c.from + by, c.to - LEAST))) };
    return { ...c, to: Math.round(Math.min(end, Math.max(c.to + by, c.from + LEAST))) };
  });
  return { ...cut, clips };
}
/** Shorter than this nothing is made by hand. */
const LEAST = 100;

/** Things that stand over each other get rows of their own. */
export function rowsOf(all: { from: number; to: number }[]): number[] {
  const ends: number[] = [];
  return all.map((one) => {
    const free = ends.findIndex((end) => end <= one.from);
    const row = free < 0 ? ends.length : free;
    ends[row] = one.to;
    return row;
  });
}

const STEPS = [100, 200, 500, 1_000, 2_000, 5_000, 10_000, 15_000, 30_000, 60_000, 120_000, 300_000, 600_000, 1_800_000, 3_600_000];
/** How far the times on the ruler are apart, so that they do not touch. `scale`: points for a millisecond. */
export const stepOf = (scale: number) => STEPS.find((s) => s * scale >= 64) ?? STEPS[STEPS.length - 1];

/** The next state backwards or forwards. Null: there is none. */
export function nextStep(v: Pick<FilmView, "film" | "steps">, forward: boolean): number | null {
  const all = v.steps.map((s) => s.n).filter((n) => (forward ? n > v.film.step : n < v.film.step));
  return all.length ? (forward ? Math.min(...all) : Math.max(...all)) : null;
}

/** What goes on, for the user. */
export function doing(task: FilmTask, files: FilmFile[], language: (code: string) => string): string {
  const name = "file" in task ? (files.find((f) => f.letter === task.file)?.name ?? task.file) : "";
  switch (task.do) {
    case "prepare":
      return `Getting ${name} ready`;
    case "words":
      return `Writing down what is said in ${name}`;
    case "look":
      return `Looking at the scenes of ${name}`;
    case "translate":
      return `Translating into ${language(task.language)}`;
    case "export":
      return "Making the video";
  }
}
