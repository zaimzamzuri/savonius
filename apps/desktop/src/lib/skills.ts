// Skills in the window: their names, the form for one, and what a message calls.

import { useEffect, useState } from "react";
import { type Problem, asProblem, get } from "./api";
import { useData } from "./data";
import type { FoundSkill, Skill, WholeSkill } from "./types";

/** What goes along with a message that calls a skill: the skill as it was then. */
export const CALLED = "application/x-skill+json";

/** The user and other programs can change the folders at any time and tell nobody. So every page that opens reads them anew. */
export function useSkills<T>(path: string | null) {
  const all = useData<T>(path, "skills");
  const { data, reload } = all;
  useEffect(() => {
    // The first time it is being read already.
    if (path !== null && data !== undefined) void reload();
  }, [path, reload]);
  return all;
}

/** Read once, when a form opens. What changes after that must not change under the user's hands. */
export function useOnce<T>(path: string | null): { data?: T; error?: Problem } {
  const [now, setNow] = useState<{ data?: T; error?: Problem }>({});
  useEffect(() => {
    if (path === null) return;
    let here = true;
    get<T>(path).then(
      (data) => here && setNow({ data }),
      (e) => here && setNow({ error: asProblem(e) }),
    );
    return () => void (here = false);
  }, [path]);
  return now;
}

/** A name as the format wants it: small letters, digits and single hyphens. */
export const asName = (text: string) =>
  text
    .normalize("NFD")
    .replace(/\p{M}/gu, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-/, "")
    .slice(0, 64);

export type SkillForm = Pick<WholeSkill, "name" | "about" | "text" | "by_hand">;
export const formOf = (s?: WholeSkill): SkillForm => ({ name: s?.name ?? "", about: s?.about ?? "", text: s?.text ?? "", by_hand: s?.by_hand ?? false });

/** What was typed and not saved, by the name of the skill. A wrong key or a click beside the form loses nothing. */
export const unsaved = new Map<string, SkillForm>();

/** Only what is different is sent. The rest may have been changed in the folder meanwhile. */
export function changesOf(form: SkillForm, was?: WholeSkill): Partial<SkillForm> {
  const now = { ...form, name: form.name.replace(/-+$/, "") };
  if (!was) return now;
  return Object.fromEntries(Object.entries(now).filter(([key, value]) => value !== was[key as keyof SkillForm]));
}

/** Those that are ticked at first. One that would take the place of the user's own, or whose text cannot be judged by reading it, only comes when they say so. */
export const atFirst = (found: FoundSkill[]) => found.filter((s) => !s.problem && !s.replaces && !s.hides).map((s) => s.name);

// Called with a message --------------------------------------------------------------------------

export type Usable = Pick<Skill, "name" | "about" | "by_hand" | "place">;

/** The beginning of a name behind a "/" at the start of a message, while somebody types it. `before`: the text up to there. */
export const typing = (before: string): string | null => /^\s*\/([a-z0-9-]*)$/i.exec(before)?.[1].toLowerCase() ?? null;

/** Those that somebody could mean who has typed so much. Two letters stand in the middle of too many words. */
export function fitting<T extends Pick<Skill, "name" | "about">>(all: T[], typed: string): T[] {
  const somewhere = (s: T) => typed.length > 2 && `${s.name} ${s.about.toLowerCase()}`.includes(typed);
  const rank = (s: T) => (s.name.startsWith(typed) ? 0 : s.name.includes(`-${typed}`) ? 1 : somewhere(s) ? 2 : 3);
  return all.filter((s) => rank(s) < 3).sort((a, b) => rank(a) - rank(b));
}

/** The message with the whole name, and where the user writes on. `spot`: where they were while typing it. */
export function call(text: string, spot: number, name: string): { text: string; spot: number } {
  const start = `${text.slice(0, text.indexOf("/"))}/${name} `;
  return { text: start + text.slice(spot).trimStart(), spot: start.length };
}
