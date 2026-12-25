// Chat websites that the user works with by hand: the app writes a text, the user takes it there and brings the answer back.

import { useData } from "./data";
import { plural } from "./format";
import type { ByHand, Errand, WebChat } from "./types";

export const useByHand = (on = true) => useData<ByHand>(on ? "/by-hand" : null, "runs", "conversations", "settings", "models", "providers");

const SIGN = "web:";
/** What answers, or has answered, is such a website and no model of the app. */
export const isByHand = (route: string | null | undefined): route is string => !!route?.startsWith(SIGN);
export const siteOf = (route: string) => route.slice(SIGN.length);

const joined = (parts: string[]) => (parts.length < 2 ? parts.join("") : `${parts.slice(0, -1).join(", ")} and ${parts.at(-1)}`);

/** What a text holds beside the question, in words. */
export function goesAlong({ about: a, goes_on }: Pick<Errand, "about" | "goes_on">): string {
  const parts = [
    a.files.length > 0 && `the text of ${a.files.length > 3 ? plural(a.files.length, "file") : joined(a.files)}`,
    a.instructions && "your instructions",
    a.summary && "a summary of what was said before",
    a.beginnings > 0 && `how ${plural(a.beginnings, "older question")} began`,
    a.turns > 0 && (goes_on ? "what was said here in the meantime" : a.turns === 1 ? "the last question with its answer" : `the last ${a.turns} questions with their answers`),
    a.notes > 0 && plural(a.notes, "note"),
    a.places.length > 0 && `${plural(a.places.length, "part")} of your files`,
  ].filter((p) => p !== false);
  const whole = parts.length ? `Your question, and with it ${joined(parts)}.` : "Only your question.";
  return a.left_out ? `${whole} ${plural(a.left_out, "older question")} had no room.` : whole;
}

/** The chat there that began with this answer, if it was not the first one. */
export const begunWith = (chats: WebChat[], message: string) => chats.find((c) => c.first_message_id === message && c.number > 1);
