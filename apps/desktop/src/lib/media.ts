// Pictures, videos, music, sounds and spoken texts that are made on this computer: their words, and what the page and the
// chats share.

import { useEffect, useRef, useState } from "react";
import { send } from "./api";
import { store, useData } from "./data";
import { number, percent, plural, took } from "./format";
import type { Dial, Maker, Makes, MediaSide, MediaView, Piece } from "./types";

export const useMedia = (on = true) => useData<MediaView>(on ? "/media" : null, "media", "making", "local", "settings", "voice");

export interface Kind {
  id: Makes;
  tab: string;
  /** What is to be written into the box. */
  ask: string;
  hint: string;
  make: string;
}
export const KINDS: Kind[] = [
  { id: "picture", tab: "Pictures", ask: "What the picture shows", hint: 'A red fox in the snow in front of a small shop, evening light. A wooden sign says "OPEN". A photo.', make: "Make the picture" },
  { id: "video", tab: "Videos", ask: "What happens", hint: "A paper boat floats down a small stream after the rain. The camera follows it slowly, close to the water.", make: "Make the video" },
  { id: "music", tab: "Music", ask: "How it sounds", hint: "Calm piano with soft strings, slow, warm", make: "Make the music" },
  { id: "sound", tab: "Sounds", ask: "What is heard", hint: "Heavy rain on a tin roof, distant thunder", make: "Make the sound" },
  { id: "speech", tab: "Speech", ask: "The text", hint: "Write or paste here what is to be read aloud.", make: "Read it into a file" },
];
export const kindOf = (id: Makes) => KINDS.find((k) => k.id === id)!;
export const sideOf = (id: Maker["makes"]): MediaSide => (id === "picture" || id === "video" ? "pictures" : "sounds");

// The form ---------------------------------------------------------------------------------------

export interface Draft {
  words: string;
  /** Null: the one that is usually taken. */
  model: string | null;
  /** Only what the user has touched, as it was typed. */
  values: Record<string, string>;
  seed: string;
  /** The picture that a video begins with. */
  first: { id: string; name: string } | null;
}
const EMPTY: Draft = { words: "", model: null, values: {}, seed: "", first: null };
const drafts = store<Partial<Record<Makes, Draft>>>({});
export const useDraft = (makes: Makes) => drafts.use()[makes] ?? EMPTY;
export const write = (makes: Makes, what: Partial<Draft>) => drafts.set((old) => ({ ...old, [makes]: { ...EMPTY, ...old[makes], ...what } }));

const typed = (value: unknown) => (value === null || value === undefined ? "" : String(value));
/** What stands in a field: what the user has typed, or else the usual value. */
export const shownIn = (d: Dial, values: Draft["values"]) => values[d.id] ?? typed(d.usual);
/** What goes along. A comma is how many people write 2.5. */
export const given = (dials: Dial[], values: Draft["values"]) =>
  Object.fromEntries(
    dials.flatMap((d): [string, string][] => {
      const text = values[d.id]?.trim();
      return text ? [[d.id, d.kind === "whole" || d.kind === "number" ? text.replace(",", ".") : text]] : [];
    }),
  );
export const shapeOf = (m: Maker, values: Draft["values"]) => {
  const [width, height] = ["width", "height"].map((id) => m.dials.find((d) => d.id === id)).map((d) => (d ? shownIn(d, values) : ""));
  return m.shapes.find(([, w, h]) => String(w) === width && String(h) === height)?.[0] ?? "";
};
const limits = (d: Dial) => (d.least !== null && d.most !== null ? `From ${number(d.least)} to ${number(d.most)}.` : "");
export const noteOf = (d: Dial) => [d.note, limits(d)].filter(Boolean).join(" ");

/** The same words and values once more, as something to go on from. The seed stays out, or exactly the same would come out. */
export function again(p: Piece) {
  const values = Object.fromEntries(Object.entries(p.values).flatMap(([id, value]) => (typed(value) ? [[id, typed(value)]] : [])));
  write(p.makes, { words: p.words, model: p.model, values, seed: "", first: p.first_id ? { id: p.first_id, name: "The same picture" } : null });
}

// What is there ----------------------------------------------------------------------------------

/** What a click on "Get it" brings along: the files of the model, and the program if it is missing. */
export function toGet(m: Maker, v: MediaView): number {
  const engine = v.engines[sideOf(m.makes)];
  const program = engine.state === "ready" || engine.work ? 0 : (engine.choices.find((c) => c.id === engine.first)?.size ?? 0);
  return m.missing + program;
}
/** All that it lacks is on its way. A part that it shares with another model may come for that one alone. */
export const comes = (m: Maker) => !m.here && m.coming.length > 0 && m.coming.reduce((n, d) => n + d.size, 0) >= m.missing;

// What is made -----------------------------------------------------------------------------------

export const isOpen = (p: Piece) => p.status === "WAITING" || p.status === "WORKING";

/** How far it is, for the user. */
export function standing(p: Piece, now: MediaView["now"]): string {
  if (p.status === "WAITING" || now?.id !== p.id) return "Waits for its turn";
  if (now.what === "waiting") return "Waits until no model is answering";
  if (now.what === "loading") return "Loading the model";
  if (now.what === "finishing") return "Almost done";
  return now.share > 0 ? `${percent(now.share)} done` : "At work";
}

const clock = (seconds: number) => `${Math.floor(Math.round(seconds) / 60)}:${String(Math.round(seconds) % 60).padStart(2, "0")}`;
/** What it is, in one line. */
export function factsOf(p: Piece): string {
  const { width, height } = p.values;
  return [width && height ? `${width} × ${height}` : "", p.seconds ? (p.makes === "video" ? plural(p.seconds, "second") : clock(p.seconds)) : "", p.model_name].filter(Boolean).join(" · ");
}
export const tookOf = (p: Piece) => (p.started_at && p.finished_at ? took(p.finished_at - p.started_at) : "");

// Files ------------------------------------------------------------------------------------------

/** A file of the engine as an address, as long as somebody shows it. Songs and videos are large, so nothing is kept. */
export function useFile(path: string | null): string {
  const [url, setUrl] = useState("");
  useEffect(() => {
    if (!path) return;
    let [on, made] = [true, ""];
    send("GET", path)
      .then((answer) => answer.blob())
      .then(
        (file) => on && setUrl((made = URL.createObjectURL(file))),
        () => {},
      );
    return () => {
      on = false;
      if (made) URL.revokeObjectURL(made);
    };
  }, [path]);
  return path ? url : "";
}

/** True from the moment on in which it comes near the part of the page that can be seen. */
export function useSeen<T extends Element>() {
  const ref = useRef<T>(null);
  const [seen, setSeen] = useState(false);
  useEffect(() => {
    if (!ref.current || seen) return;
    const watch = new IntersectionObserver((all) => all.some((e) => e.isIntersecting) && setSeen(true), { rootMargin: "300px" });
    watch.observe(ref.current);
    return () => watch.disconnect();
  }, [seen]);
  return [ref, seen] as const;
}
