// The user's own PCs: this one, the others that help it, and which of them a page is about.

import { createContext, useContext } from "react";
import { patch } from "./api";
import { useData } from "./data";
import { plural, size } from "./format";
import { known } from "./local";
import { change } from "./state";
import type { About, Helper, Machine, PcsView, Settings } from "./types";

/** What the engine calls this one. */
export const THIS_PC = "this-pc";
export const usePcs = () => useData<PcsView>("/pcs", "pcs", "local", "settings");

/** The PC whose models are shown. */
export interface At {
  /** Null: the one that the app runs on. */
  id: string | null;
  /** For the middle of a sentence. */
  name: string;
  title: string;
  /** Where the engine is asked about the models there. */
  base: string;
}
export const HERE: At = { id: null, name: "this computer", title: "This computer", base: "/local" };
export const there = ({ id, name }: { id: string; name: string }): At => ({ id, name, title: name, base: `/pcs/${id}/local` });

const Place = createContext(HERE);
export const OnPc = Place.Provider;
export const useAt = () => useContext(Place);
/** What the engine calls it when something changes there. */
export const topicOf = (at: At) => (at.id ? `local:${at.id}` : "local");
/** What a model there is called in the list of all models. */
export const routeOf = (at: At, model: string) => `${at.id ?? THIS_PC}:${model}`;

export type Local = Settings["local"];
/** Null brings the usual value back. */
export const changeLocal = async (at: At, what: { [K in keyof Local]?: Local[K] | null }) => {
  if (at.id) await patch(`${at.base}/settings`, what);
  else await change({ local: what });
};

/** What does the work, and how much of its memory is free. */
export function hardware({ cards: [card], memory }: Machine): string {
  if (!card) return memory.total ? `No graphics card, ${size(memory.free)} RAM free` : "";
  if (card.shared) return `${known(card.name)}, ${size(memory.free)} of ${size(memory.total)} free`;
  return [known(card.name), card.free === null ? size(card.memory) : `${size(card.free)} free`].join(", ");
}
export function models({ models, awake, trying }: About): string {
  if (trying) return `Optimize tries out ${trying}`;
  if (!models.length) return "No model yet";
  return [plural(models.length, "model"), awake.length > 0 && `${awake.length} in memory`].filter(Boolean).join(", ");
}

type Pc = Pick<Helper, "id" | "name" | "about">;
export const all = (v: PcsView): Pc[] => [{ id: THIS_PC, name: v.here.name, about: v.here }, ...v.helpers];

/** Who can be given a kind of work: a PC, which then takes whichever of its models suits best, or one model there. */
export function choices(v: PcsView, work: string, now: string): [string, string][] {
  const list: [string, string][] = [["", "The app decides"]];
  for (const { id, name, about } of all(v)) {
    const able = about.models.filter((m) => work !== "vision" || m.caps.input.includes("image"));
    if (!able.length) continue;
    list.push([id, id === THIS_PC ? `${HERE.title}, any model` : `${name}, any model`]);
    for (const m of able) list.push([`${id}:${m.id}`, `${id === THIS_PC ? HERE.title : name}: ${m.name ?? m.id}`]);
  }
  if (now && !list.some(([id]) => id === now)) {
    const [pc, ...model] = now.split(":");
    const name = pc === THIS_PC ? HERE.title : (v.helpers.find((h) => h.id === pc)?.name ?? "Another PC");
    list.push([now, model.length ? `${name}: ${model.join(":")}, not there now` : `${name}, has no model for it`]);
  }
  return list;
}
/** The one that was given this work, if it cannot do it right now. */
export function away(v: PcsView, who: string | undefined): Helper | undefined {
  const [id] = (who ?? "").split(":");
  return v.helpers.find((h) => h.id === id && h.state !== "on");
}
