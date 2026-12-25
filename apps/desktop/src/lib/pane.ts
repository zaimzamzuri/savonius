// The page beside the chat: its pictures on their way in, and what the user does on it on its way out.

import { post } from "./api";
import type { LiveState } from "./types";

/** The kind of file that says what the user points at. */
export const POINTED = "application/x-pointed+json";

// The pictures -----------------------------------------------------------------------------------

export type Head = { kind: "picture"; mime: string } | { kind: "state"; state: LiveState } | { kind: "alive" } | { kind: "end" };

/** Every piece of the endless answer: how long its words are, how long its picture is, the words, the picture. */
export async function* pieces(body: ReadableStream<Uint8Array>): AsyncGenerator<[Head, Uint8Array<ArrayBuffer>]> {
  const reader = body.getReader();
  let rest = new Uint8Array(0);
  const take = async (n: number) => {
    const parts: Uint8Array[] = [rest];
    let have = rest.length;
    while (have < n) {
      const { done, value } = await reader.read();
      if (done) return null;
      parts.push(value);
      have += value.length;
    }
    if (parts.length > 1) {
      rest = new Uint8Array(have);
      let at = 0;
      for (const part of parts) {
        rest.set(part, at);
        at += part.length;
      }
    }
    const out = rest.subarray(0, n);
    rest = rest.subarray(n);
    return out;
  };
  try {
    for (;;) {
      const sizes = await take(8);
      if (!sizes) return;
      const read = new DataView(sizes.buffer, sizes.byteOffset, 8);
      const head = await take(read.getUint32(0, true));
      const picture = head && (await take(read.getUint32(4, true)));
      if (!picture) return;
      yield [JSON.parse(new TextDecoder().decode(head)) as Head, picture];
    }
  } finally {
    reader.cancel().catch(() => {});
  }
}

// Where the page is drawn ------------------------------------------------------------------------

export interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}
/** The place for the page, as the engine wants to know it. */
export interface Room {
  width: number;
  height: number;
  /** How many points of the screen one point of the window has. */
  ratio: number;
  phone: boolean;
}

/** Around the page of a phone there is a little air. */
const AIR = 14;

/** In whole points of the screen, because a page that has a half of one is a little blurred everywhere. */
export function roomIn(place: Box, ratio: number, phone: boolean): Room {
  const whole = (n: number) => Math.floor(Math.max(0, n) * ratio) / ratio;
  const air = phone ? 2 * AIR : 0;
  return { width: whole(place.width - air), height: whole(place.height - air), ratio, phone };
}

/** Where in its place a page of this size is drawn: whole, never larger than it is, and on whole points of the screen. */
export function drawnIn(place: Box, page: { width: number; height: number }, ratio: number, phone: boolean): Box {
  const room = roomIn(place, ratio, phone);
  const scale = Math.min(room.width / page.width, room.height / page.height, 1);
  const whole = (n: number) => Math.round(n * ratio) / ratio;
  const width = whole(page.width * scale);
  const height = whole(page.height * scale);
  return {
    left: whole(place.left + (place.width - width) / 2) - place.left,
    top: whole(place.top + (phone ? (place.height - height) / 2 : 0)) - place.top,
    width,
    height,
  };
}

// What the user does -----------------------------------------------------------------------------

/** `held`: the buttons that are down. `with`: Alt 1, Ctrl 2, Meta 4, Shift 8. Places are points of the page. */
export type Act =
  | { do: "move"; x: number; y: number; held: number; with: number }
  | { do: "press" | "release"; x: number; y: number; button: number; held: number; with: number; times: number }
  | { do: "wheel"; x: number; y: number; dx: number; dy: number; with: number }
  | { do: "key"; down: boolean; key: string; code: string; number: number; text: string; with: number; again: boolean }
  | { do: "text"; text: string };

/** A list of the page that opened. The browser draws it outside of the page, so the window has to. */
export interface List extends Pick<Box, "width" | "height"> {
  x: number;
  y: number;
  chosen: number;
  entries: { text: string; off: boolean; group: string }[];
}
export interface Done {
  /** The mouse pointer that belongs there. */
  cursor: string | null;
  list: List | null;
}
/** What is under the pointer. */
export interface Spot extends Pick<Box, "width" | "height"> {
  x: number;
  y: number;
  kind: string;
  name: string;
}

/** Puts it to what waits. A mouse tells far more often than anybody needs, so of its way only the end counts. */
export function queue(waiting: Act[], act: Act) {
  const last = waiting.at(-1);
  if (act.do === "move" && last?.do === "move" && last.held === act.held) waiting[waiting.length - 1] = act;
  else if (act.do === "wheel" && last?.do === "wheel" && last.with === act.with) waiting[waiting.length - 1] = { ...act, dx: last.dx + act.dx, dy: last.dy + act.dy };
  else waiting.push(act);
}

/** Tells the engine what the user does, one message after the other, so that nothing overtakes anything. */
export function hand(id: string, done: (d: Done) => void, tell = (acts: Act[]) => post<Done>(`/live/${id}/use`, { acts })) {
  let waiting: Act[] = [];
  let work: Promise<void> | null = null;
  const go = async () => {
    while (waiting.length) {
      const acts = waiting;
      waiting = [];
      // What did not arrive is not done later: the page has moved on by then.
      await tell(acts).then(done, () => {});
    }
    work = null;
  };
  return {
    act(act: Act) {
      queue(waiting, act);
      work ??= go();
    },
    /** Once everything up to now has arrived. */
    settled: () => work ?? Promise.resolve(),
  };
}

/** Counts how often in a row the same place was clicked, because a double click is more than two clicks. */
export function clicks() {
  let last = { x: 0, y: 0, button: -1, at: 0, times: 0 };
  return (x: number, y: number, button: number, at: number) => {
    const same = button === last.button && at - last.at < 500 && Math.hypot(x - last.x, y - last.y) < 5;
    last = { x, y, button, at, times: same && last.times < 3 ? last.times + 1 : 1 };
    return last.times;
  };
}

export interface KeyLike {
  key: string;
  code: string;
  keyCode: number;
  altKey: boolean;
  ctrlKey: boolean;
  metaKey: boolean;
  shiftKey: boolean;
  repeat: boolean;
  isComposing: boolean;
  getModifierState: (name: string) => boolean;
}
const SHIFT = 8;
export const withOf = (e: Pick<KeyLike, "altKey" | "ctrlKey" | "metaKey" | "shiftKey">) =>
  (e.altKey ? 1 : 0) | (e.ctrlKey ? 2 : 0) | (e.metaKey ? 4 : 0) | (e.shiftKey ? SHIFT : 0);

/** What a key means to the window itself, although the page has the keyboard. */
export type Meaning = "leave" | "again" | "back" | "forward" | "copy" | "cut" | "paste";
export function meaningOf(e: KeyLike): Meaning | null {
  const ctrl = (e.ctrlKey || e.metaKey) && !e.altKey;
  const key = e.key.toLowerCase();
  // There has to be a key that gets out again, for everybody who works without a mouse.
  if (key === "f6") return "leave";
  if (key === "f5" || (ctrl && key === "r")) return "again";
  if (e.altKey && !e.ctrlKey && !e.metaKey && (key === "arrowleft" || key === "arrowright")) return key === "arrowleft" ? "back" : "forward";
  if (ctrl && !e.shiftKey) return ({ c: "copy", x: "cut", v: "paste" } as const)[key] ?? null;
  return null;
}

/** A key for the page. Null: something is being put together out of several keys, and its words come in another way. */
export function keyOf(e: KeyLike, down: boolean): Act | null {
  if (e.isComposing || e.keyCode === 229 || ["Dead", "Process", "Unidentified"].includes(e.key)) return null;
  const sign = [...e.key].length === 1;
  // Windows tells of Ctrl and Alt when AltGr writes a sign, and a Mac tells of Alt.
  const special = sign && (e.getModifierState("AltGraph") || (e.altKey && !e.ctrlKey && !e.metaKey && e.key > "~"));
  const alone = !(e.ctrlKey || e.metaKey || e.altKey);
  const text = !down ? "" : sign && (special || alone) ? e.key : e.key === "Enter" && alone ? "\r" : "";
  return { do: "key", down, key: e.key, code: e.code, number: e.keyCode, text, with: special ? (e.shiftKey ? SHIFT : 0) : withOf(e), again: e.repeat };
}

// Its address ------------------------------------------------------------------------------------

/** The address as the user reads and types it: a page of the project by its file, one on this computer without "http://". */
export function addressOf(now: Pick<LiveState, "file" | "local"> & { shown: { url: string } | null }): string {
  const url = now.shown?.url ?? "";
  if (now.file) {
    const more = url.search(/[?#]/);
    return now.file + (more < 0 ? "" : url.slice(more));
  }
  return now.local ? url.replace(/^http:\/\//, "").replace(/^([^/?#]+)\/$/, "$1") : url;
}
/** Only the name of the site, for a sentence. */
export function siteOf(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}
