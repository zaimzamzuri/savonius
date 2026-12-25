// What of an answer is read aloud, and in which pieces. Models write Markdown, and people do not speak like that: code stays
// silent, of a long path only the name of the file is said, and marks are left out.

export interface Piece {
  text: string;
  /** Where the next piece begins in the answer. */
  to: number;
  /** A part of the answer ends here, so there is a longer pause. */
  rests: boolean;
}

// In letters. Kokoro stumbles over a few words and hurries through long texts, so its makers say.
const SHORT = 20;
const ENOUGH = 100;
const MOST = 220;
const LONGEST = 320;
/** The first piece should come soon, so a long sentence is not awaited. */
const SOON = 120;

const DENSE = /[\u3040-\u30ff\u3400-\u9fff\uac00-\ud7af]/g;
/** A Chinese, Japanese or Korean sign takes about as long as three letters. */
const long = (text: string) => text.length + 2 * (text.match(DENSE)?.length ?? 0);

/**
 * The next piece of an answer from here on. Null: nothing is complete yet. Without a text: there is only something that is
 * not read. `done`: the answer does not grow any more.
 */
export function next(answer: string, from: number, done: boolean, first = false): Piece | null {
  let [at, text, rests] = [from, "", false];
  while (long(text) < (first ? SHORT : ENOUGH)) {
    const part = unit(answer, at, done, first && !text);
    if (!part || (text && long(text) + long(part.text) > MOST)) break;
    at = part.to;
    rests = part.rests;
    if (part.text) text = text ? `${text} ${part.text}` : part.text;
  }
  if (at === from || (text && long(text) < SHORT && !done)) return null;
  return { text, to: at, rests };
}

/** One sentence, heading, item of a list or row of a table. */
function unit(answer: string, from: number, done: boolean, first: boolean): Piece | null {
  let at = from;
  while (at < answer.length && /\s/.test(answer[at])) at++;
  if (at === answer.length) return done && at > from ? { text: "", to: at, rests: true } : null;
  const begins = !answer.slice(answer.lastIndexOf("\n", at - 1) + 1, at).trim();
  const stop = answer.indexOf("\n", at);
  const whole = stop >= 0 || done;
  const end = stop < 0 ? answer.length : stop;
  const line = answer.slice(at, end);
  const silent = (to: number): Piece => ({ text: "", to, rests: true });
  let number = "";
  if (begins) {
    const fence = /^(`{3,}|~{3,})/.exec(line)?.[1];
    if (fence) {
      const close = new RegExp(`\\n[ \\t>]*${fence[0]}{${fence.length},}[ \\t]*(?=\\n${done ? "|$" : ""})`, "g");
      close.lastIndex = at;
      const found = close.exec(answer);
      return found ? silent(found.index + found[0].length) : done ? silent(answer.length) : null;
    }
    // It is not clear yet what this will be: an item, code, or a word in bold letters.
    if (!whole && /^[\s`~|#>*+\-_=\d.)[\]]*$/.test(line)) return null;
    if (line.startsWith("|")) {
      if (!whole) return null;
      const cells = line.split(/(?<!\\)\|/).map((c) => say(c)).filter(Boolean);
      return { text: cells.length ? `${cells.join(", ")}.` : "", to: end, rests: true };
    }
    if (/^([-*_=])(\s*\1){2,}\s*$/.test(line)) return silent(end);
    const mark = /^(?:#{1,6}\s+|>\s?|[-*+\u2022]\s+(?:\[[ xX]\]\s+)?|\d{1,9}[.)]\s+)+/.exec(line)?.[0] ?? "";
    number = /(\d{1,9})[.)]\s+$/.exec(mark)?.[1] ?? "";
    at += mark.length;
  }
  const body = answer.slice(at, end);
  const ends = sentence(body) || (whole ? body.length : 0);
  const all = body.slice(0, ends || body.length);
  const much = long(say(all));
  const place = (limit: number) => comma(all, Math.round((all.length * limit) / much));
  // Half a sentence is only read if it goes on for long.
  const cut = much > LONGEST ? place(LONGEST) || all.lastIndexOf(" ", (all.length * LONGEST) / much) + 1 : first && much > SOON ? place(SOON) : 0;
  const size = cut || ends;
  if (!size) return null;
  let text = say(body.slice(0, size));
  if (text && !cut && !/[.!?…:;,。！？、，；：]["'”’)»」』）]*$/.test(text)) text += ".";
  return { text: text && number ? `${number}. ${text}` : text, to: at + size, rests: at + size === end };
}

const SHORTENED = /^\W*(mr|mrs|ms|dr|prof|st|vs|no|nr|fig|e\.g|i\.e|z\.b|[a-hj-z])$/i;
/** Where the first sentence ends, or 0 if it does not end here. */
function sentence(text: string): number {
  for (const m of text.matchAll(/[.!?…]+["'”’)\]*_~]*(?=\s+(\S))|[。！？]+["'”’」』）]*/g)) {
    // "approx. five" and "Dr. Lee" go on.
    const word = /(\S+)$/.exec(text.slice(0, m.index))?.[1] ?? "";
    if (m[0][0] === "." && m[1] && (/\p{Ll}/u.test(m[1]) || SHORTENED.test(word))) continue;
    return m.index + m[0].length;
  }
  return 0;
}

/** Behind the last comma before this place, if that is not too early. */
function comma(text: string, before: number): number {
  const marks = [...text.slice(0, before).matchAll(/[,;:)\u2013\u2014](?=\s)|[、，；：]/g)];
  const at = marks.length ? marks.at(-1)!.index + 1 : 0;
  return at > before / 3 ? at : 0;
}

const ENTITIES: Record<string, string> = { amp: "&", lt: "<", gt: ">", quot: '"', "#39": "'", nbsp: " " };
const EMOJI = /[\p{Extended_Pictographic}\u{1f1e6}-\u{1f1ff}\u{1f3fb}-\u{1f3ff}\u200d\ufe0f\u20e3]+/gu;

/** One line of Markdown as somebody would say it. Empty: there is nothing to say. */
export function say(line: string): string {
  const text = line
    .replace(/!?\[([^\]]*)\]\((?:[^()]|\([^()]*\))*\)/g, "$1")
    .replace(/\[\^[^\]]*\]/g, "")
    .replace(/(`+)(.+?)\1/g, (_, _marks, code: string) => ` ${called(code)} `)
    .replace(/<?https?:\/\/(?:www\.)?([^\s/<>)"']+)(?:[^\s<>)"']*[^\s<>)"'.,;:!?])?>?/gi, "$1")
    .replace(/<\/?[a-z][^>]*>/gi, " ")
    .replace(/&(amp|lt|gt|quot|#39|nbsp);/g, (_, e: string) => ENTITIES[e])
    .replace(/(?:[\w.@~:-]*[\\/]){2,}[\w.-]+/g, (path) => (/^([/~.]|[a-z]:)|\\|\.[a-z]\w*$/i.test(path) ? called(path) : path))
    .replace(/\\([\\`*_{}[\]()#+\-.!|~>])/g, "$1")
    .replace(/\*\*|__|~~/g, "")
    .replace(/(?<![\p{L}\p{N}])[*_]+(?=\S)|(?<=\S)[*_]+(?![\p{L}\p{N}])/gu, "")
    .replace(EMOJI, " ")
    .replace(/\s*(?:→|⇒|=>|->|\|)\s*/g, ", ")
    .replace(/[`[\]{}<>_]+/g, " ")
    .replace(/\s+/g, " ")
    .replace(/\(\s*\)/g, "")
    .replace(/ (?=[,.;:!?…)]+(\s|$))/g, "")
    // Both readers swallow the point in "github.com", and make one word of "read/write".
    .replace(/[\p{L}\p{N}_.-]+/gu, (word) => (/^(\p{L}\.)+\p{L}?$/u.test(word) ? word : word.replace(/^\.(?=\p{L})/u, "dot ").replace(/(?<=\p{L})\.(?=[\p{L}\p{N}])|(?<=\p{N})\.(?=\p{L})/gu, " dot ")))
    .replace(/(?<=\p{L}{2})\/(?=\p{L}{2})/gu, " ")
    .trim();
  return /[\p{L}\p{N}]/u.test(text) ? text : "";
}

/** The name of a file, a command or a function. Whole lines of code are left out. */
function called(code: string): string {
  const short = code.trim().replace(/\(\)/g, "");
  if (short.length > 60 || (short.match(/[{}()[\]=<>;|&$*^]/g)?.length ?? 0) > 2) return "";
  const last = /\s/.test(short) ? short : (short.split(/[\\/]+/).filter(Boolean).at(-1) ?? "");
  return last
    .replace(/(^|\s)-+(?=\w)/g, "$1")
    .replace(/(?<=[\p{Ll}\d])(?=\p{Lu})/gu, " ")
    .replace(/_+/g, " ");
}

// Words that say which language it is, because hardly any other one has them.
const ENGLISH = new Set("the and are you your this that these with have has it its to be been can will would should could what which when how from not there they their if but about than then any just my of is".split(" "));
const OTHER = new Set(
  "yang dan untuk saya anda ini itu dengan tidak akan dalam boleh sudah dah ada el los las que para con una por es est\u00e1 le les des une est pour dans vous je pas der das und ist nicht ein eine ich sie mit auch os uma n\u00e3o voc\u00ea il che di per sono non het een van de niet ik zijn nie jest si\u0119 na bir ve bu i\u00e7in och att det som er og jeg den ang ng sa mga ya wa kwa ni".split(" "),
);
/** Null: too few words to tell. */
export function isEnglish(text: string): boolean | null {
  const letters = text.match(/\p{L}/gu)?.length ?? 0;
  const latin = text.match(/[a-zA-Z]/g)?.length ?? 0;
  if (letters >= 2 && latin < letters * 0.8) return false;
  const words = text.toLowerCase().match(/\p{L}+/gu) ?? [];
  const [english, other] = [ENGLISH, OTHER].map((set) => words.filter((w) => set.has(w)).length);
  if (english === other) return words.length >= 12 && !english ? false : null;
  return english > other;
}
