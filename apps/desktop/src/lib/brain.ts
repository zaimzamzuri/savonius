// What the app keeps for later chats, in words for people.

import type { Tone } from "../ui";
import { post, remove } from "./api";
import { useData } from "./data";
import { plural } from "./format";
import type { BroughtIn, Finder, Note, NotesOf } from "./types";

export const KINDS: Record<string, [string, Tone]> = {
  fact: ["Fact", "plain"],
  decision: ["Decision", "accent"],
  lesson: ["Lesson", "good"],
  requirement: ["Must", "good"],
  constraint: ["Must not", "bad"],
  convention: ["Habit", "plain"],
  file: ["File", "plain"],
  bug: ["Fault", "warn"],
  note: ["Note", "plain"],
};
export const KIND_LIST = Object.entries(KINDS).map(([id, [name]]): [string, string] => [id, name]);
export const kindOf = (n: Pick<Note, "kind">): [string, Tone] => KINDS[n.kind] ?? [n.kind, "plain"];

export const useFinder = (on = true) => useData<Finder>(on ? "/brain/meaning" : null, "local", "notes", "settings", "pcs");

/** All of them together, over all places. */
export const sumOf = (counts: NotesOf[], what: "notes" | "waiting" | "off" | "private" | "learned") => counts.reduce((n, c) => n + c[what], 0);

/** A yes, or no more of it. */
export const keep = (ids: string[]) => post("/notes/many", { ids, change: { state: "on" } });
export const drop = (ids: string[]) => (ids.length === 1 ? remove(`/notes/${ids[0]}`) : post("/notes/many", { ids, remove: true }));

/** "Learned 2 things, 1 waits for your OK." */
export function learnedText(notes: Pick<Note, "state">[]): string {
  const waiting = notes.filter((n) => n.state === "waiting").length;
  const all = `Learned ${plural(notes.length, "thing")}`;
  if (!waiting) return all;
  return notes.length === 1 ? "Learned 1 thing, and it waits for your OK" : `${all}, ${waiting === 1 ? "1 waits" : `${waiting} wait`} for your OK`;
}

/** What became of the notes in a file. */
export function broughtText({ added, renewed, same, left_out }: BroughtIn): string {
  const parts = [
    added > 0 && `${plural(added, "note")} came in`,
    renewed > 0 && `${plural(renewed, "note")} ${renewed === 1 ? "is" : "are"} newer now`,
    same > 0 && `${plural(same, "note")} ${same === 1 ? "was" : "were"} here already`,
    left_out > 0 && `${plural(left_out, "note")} stayed out`,
  ].filter(Boolean);
  return parts.length ? `${parts.join(", ")}.` : "There was nothing in it.";
}
