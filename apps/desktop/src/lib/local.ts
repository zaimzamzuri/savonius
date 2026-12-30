// Words and sums for the models on the user's own PCs.

import type { Tone } from "../ui";
import { number, size } from "./format";
import type { Fit, Goal, LocalDownload, LocalModel, LocalView, Machine, Outcome, Remote, Runs, Taken, Trial } from "./types";

/** The program that runs a model, as people know it. */
export const TITLES: Record<Runs, string> = { llama: "llama.cpp", mlx: "MLX", openvino: "OpenVINO", strata: "Strata", betelgeuse: "Betelgeuse" };
/** How it stands on that computer. */
export const engineOf = (v: Pick<LocalView, "engine" | "other" | "more">, runs: Runs) => (!(runs in TITLES) || runs === "llama" ? v.engine : ([v.other, ...(v.more ?? [])].find((e) => e?.runs === runs) ?? null));
/** What really runs a model here. */
export const runnerOf = (m: Pick<LocalModel, "runs" | "runner">) => m.runner ?? m.runs;

/** The part of a card's or a processor's name that people know it by. */
export const known = (name: string) =>
  name
    .replace(/\((R|TM|C)\)/gi, "")
    .replace(/^\d+th Gen /i, "")
    .replace(/^(NVIDIA GeForce|NVIDIA|AMD|Intel) +/i, "")
    .replace(/( with Radeon.*| (\w+-Core )?Processor.*| CPU\b.*| @.*)$/i, "")
    .replace(/ +/g, " ")
    .trim() || name;

/** Graphics in a processor by Intel, where they are all there is and OpenVINO works with them. */
export const builtIn = (v: Pick<LocalView, "machine" | "other">) => (v.machine.cards.length || v.other?.runs !== "openvino" ? undefined : v.machine.built_in?.find((c) => c.maker === "intel"));

/** The graphics part of a Mac works in the RAM, so there is only one memory to speak of. */
export const oneMemory = (m: Pick<Machine, "cards">) => !!m.cards[0]?.shared;

const FIT: Record<Fit, [Tone, string, string]> = {
  card: ["good", "Runs fast", "All of it fits on the graphics card."],
  shared: ["good", "Runs well", "The graphics card does the heavy part, and the RAM holds the rest."],
  slow: ["warn", "Runs slowly", "It does not fit on the graphics card, and the part in RAM makes it slow."],
  ram: ["plain", "Without a card", "The processor does all the work, from RAM."],
  too_large: ["bad", "Too large", "There is not enough memory for it."],
};
const FIT_IN_ONE: Partial<typeof FIT> = {
  card: ["good", "Runs well", "All of it fits where the graphics part of the chip works."],
  slow: ["warn", "Runs slowly", "It is large for this chip and its memory, so it writes slowly."],
};
/** OpenVINO also works on the graphics in a processor, and they use the RAM. */
const FROM_RAM: [Tone, string, string] = ["plain", "Runs from RAM", "The processor does the work, together with the graphics in it if there are any."];
/** Strata keeps the experts in RAM, and what finds no room there stays on the drive. */
const FROM_DRIVE: [Tone, string, string] = ["warn", "Runs slowly", "There is less RAM than it asks for, so it reads a part of itself from the drive all the time."];
/** What the size of a model means on this computer. */
export const fitOf = (fit: Fit, machine: Machine, runs: Runs = "llama") => (runs === "strata" && fit === "slow" ? FROM_DRIVE : runs === "openvino" && fit === "ram" ? FROM_RAM : (oneMemory(machine) && FIT_IN_ONE[fit]) || FIT[fit]);

export const GOALS: [Goal, string, string][] = [
  ["balanced", "Balanced", "Fast, and it remembers as much as costs no speed."],
  ["fastest", "Fastest", "The best speed. It remembers less of a long chat."],
  ["longest", "Longest memory", "It remembers as much as it can without becoming much slower. For long work on code."],
];

/**
 * "maker/model", from the name itself, from an address at Hugging Face, or from what llama.cpp takes, with the variant
 * behind a colon. Null: these are words to search for.
 */
export function repoOf(text: string): string | null {
  const typed = text.trim();
  const rest = typed.replace(/^(https?:\/\/)?(www\.)?(huggingface\.co|hf\.co)\//i, "");
  const found = /^([\w.+-]+\/[\w.+-]+)(:[\w.-]+)?/.exec(rest);
  // Typed by hand it has to be the name and nothing else.
  return found && (rest !== typed || found[0] === rest) ? found[1] : null;
}

export const perSecond = (n: number) => number(n < 10 ? n : Math.round(n));
export const speeds = (t: Trial) => `Reads ${perSecond(t.speed.reading)} and writes ${perSecond(t.speed.writing)} tokens a second`;

/** How much more it does in the same time than before: 0.35 is 35% more. */
export function gain({ before, after }: Outcome): number {
  return before.step > 0 && after.step > 0 ? before.step / after.step - 1 : 0;
}

/** Where the parts of a model are. */
export function places(t: Taken, eyesInRam: boolean): { card: number; ram: number } {
  const eyesOnCard = !eyesInRam && t.card > 0;
  return { card: t.card + (eyesOnCard ? t.eyes : 0), ram: t.ram + (eyesOnCard ? 0 : t.eyes) };
}
export function lies(t: Taken, eyesInRam: boolean, one: boolean): string {
  const { card, ram } = places(t, eyesInRam);
  if (one) return `${size(card + ram)} of memory`;
  return [card > 0 && `${size(card)} on the card`, ram > 0 && `${size(ram)} in RAM`].filter(Boolean).join(", ");
}

const about = (ms: number) => {
  const minutes = Math.ceil(ms / 60_000);
  return minutes <= 1 ? "less than a minute" : minutes < 60 ? `about ${minutes} min` : `about ${Math.floor(minutes / 60)} h ${minutes % 60} min`;
};
/** How a download stands, in one line. */
export function onItsWay(d: Pick<LocalDownload, "state" | "size" | "done" | "speed" | "waits">): string {
  if (d.state === "waiting") return `${size(d.size)}, waits for its turn`;
  if (d.state === "stopped") return `${size(d.size)}, stopped`;
  if (d.state === "failed") return `${size(d.size)}, did not arrive`;
  const done = d.done ?? 0;
  if (d.waits) return `${size(done)} of ${size(d.size)} · ${d.waits} The app keeps trying.`;
  const left = d.speed ? `${about(((d.size - done) / d.speed) * 1000)} left` : "";
  return [`${size(done)} of ${size(d.size)}`, d.speed && `${size(d.speed)} a second`, left].filter(Boolean).join(" · ");
}

/** The smallest of the files that do the same. */
export const smallest = <T extends { file: Remote }>(all: T[]): T | undefined => all.reduce<T | undefined>((a, b) => (a && a.file.size <= b.file.size ? a : b), undefined);
export const sum = (files: (Remote | null | undefined)[]) => files.reduce((n, f) => n + (f?.size ?? 0), 0);
